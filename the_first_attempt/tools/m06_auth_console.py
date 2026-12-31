#!/usr/bin/env python3
# SPDX-License-Identifier: Apache-2.0
"""Protected native prompt runner. Private inputs never enter action receipts.

Only kernel-authored raw frames drive password injection; decoded application
output cannot manufacture a prompt. This is automated evidence, not a claim of
independent human review. The caller owns fresh provisioning and source receipts.
"""
from dataclasses import dataclass, field
import hashlib
import json
import os
from pathlib import Path
import re
import select
import sys
import shutil
import subprocess
import tempfile
import time
from m01_qemu import CODE, VARS, decode_console, fatal_diagnostic
from m05_init_verify import Monitor
from qemu_entropy import devices, StalledEntropy
from protected_input import ProtectedInput
from protected_display import ProtectedDisplay

AUTH = re.compile(rb'PINGU-AUTH/1 sequence=([0-9]+) kind=([1-9]) request=([0-9]+) target=([0-9a-f]{32})$')
COMMAND = re.compile(rb'PINGU-COMMAND/1 prompt=([0-9]+)$')


DEVELOPMENT_END = re.compile(
    rb'PINGU-DEVELOPMENT-ENDED/1 reference=([0-9a-f]{32}) process=([1-9][0-9]*) '
    rb'slot=([1-9][0-9]*) generation=([1-9][0-9]*) domain=([1-9][0-9]*) '
    rb'facts=root-validated-birth end=(kernel-exited|kernel-generation-gone)$')


def development_ended(line):
    """Accept raw native framing only, never decoded application console text."""
    if not line.startswith(b'PINGU-DEVELOPMENT-ENDED/'):
        return None
    match = DEVELOPMENT_END.fullmatch(line)
    if match is None or match[1] == b'0' * 32:
        raise ValueError('malformed native development end marker')
    numbers = [int(match[n]) for n in range(2, 6)]
    if any(n >= 1 << bits for n, bits in zip(numbers, (64, 64, 32, 64))):
        raise ValueError('overflowing native development end marker')
    return dict(reference=match[1].decode(), process=numbers[0], slot=numbers[1],
                generation=numbers[2], domain=numbers[3], end=match[6].decode(),
                facts='root-validated-birth')


class DevelopmentEnds:
    """One-shot native evidence, independent of protected prompt sequences."""
    def __init__(self):
        self.seen = set()
        self.pending = []
        self.records = []

    def observe(self, line):
        value = development_ended(line)
        if value is None:
            return
        key = (value['reference'], value['process'], value['slot'], value['generation'], value['domain'])
        if key in self.seen:
            raise ValueError('duplicate native development end marker')
        self.seen.add(key)
        self.pending.append(value)
        self.records.append(value)

    def take(self):
        if len(self.pending) != 1:
            raise ValueError('missing or ambiguous native development end marker')
        return self.pending.pop()


@dataclass(frozen=True)
class ControllerApplication:
    """Public selector captured from the exact protected Root setup record."""
    identifier: bytes

    def __post_init__(self):
        if (type(self.identifier) is not bytes
                or re.fullmatch(rb'[0-9a-f]{32}', self.identifier) is None
                or self.identifier == b'0' * 32):
            raise ValueError('invalid protected controller AppID')


def capture_controller_application(segment):
    scope = re.findall(rb'Development scope committed application=[0-9a-f]{32} revision=[0-9]+ '
                       rb'delegate=[0-9a-f]{32} controller_job=([0-9a-f]{32}) expires=[0-9]+', segment)
    controllers = re.findall(rb'Development controller_application=([0-9a-f]{32}) '
                             rb'controller_job=([0-9a-f]{32}); no new B job inherits this scope', segment)
    if (len(scope) != 1 or len(controllers) != 1
            or segment.count(b'controller_application=') != 1
            or scope[0] != controllers[0][1]):
        raise ValueError('missing or ambiguous protected controller application metadata')
    return ControllerApplication(controllers[0][0])


@dataclass(frozen=True)
class RetireController:
    name: str
    revision: int

    def __call__(self, captures):
        controller = captures.get(self.name)
        if (type(controller) is not ControllerApplication or type(self.revision) is not int
                or not 0 < self.revision < 1 << 64):
            raise ValueError('controller retirement requires a typed protected AppID capture')
        return b'app retire ' + controller.identifier + b' ' + str(self.revision).encode() + b'\n'


@dataclass(repr=False)
class Step:
    label: str
    # auth:<kind>, command, or a decoded output substring. Only raw trusted
    # framing accepts the first two. Input bytes deliberately have no repr.
    trigger: object
    payload: bytes = field(repr=False, default=b'')
    expect: bytes = b''
    private: bool = False
    secret_value: bytes | None = field(repr=False, default=None)
    output: bytes | None = None
    exit_status: int | None = None
    forbid: bytes | None = None
    # A read-only probe, idempotent unless explicitly marked navigation below.
    # Only trusted command frames repeat it under the run deadline; never input
    # to a private password prompt.
    # payload, if present, is sent once only after the probe succeeds.
    until: bytes | None = None
    poll: bytes | None = field(repr=False, default=None)
    # Explicit stateful metadata navigation is distinct from idempotent probes.
    # Only this literal read-only status command is allowed, with a finite budget.
    readonly_navigation: bool = False
    poll_limit: int | None = None
    # Public Root vault metadata only; dynamic commands never carry passwords.
    capture_vault_id: tuple[str, bytes] | None = None
    payload_from: object = field(repr=False, default=None)
    capture_controller: str | None = None


def framed(line):
    match = AUTH.fullmatch(line)
    if match:
        return 'auth:' + match[2].decode(), int(match[1])
    match = COMMAND.fullmatch(line)
    if match:
        return 'command', int(match[1])
    return None


def validate_steps(steps):
    for step in steps or []:
        if step.trigger == 'development-ended' and (step.private or step.secret_value is not None):
            raise ValueError('native development end marker cannot trigger private input')
        if step.payload_from is not None and (not callable(step.payload_from) or step.private or step.payload or step.secret_value is not None):
            raise ValueError('dynamic commands accept public captured vault IDs only')
        if step.capture_controller is not None and (
                step.private or step.secret_value is not None or step.trigger != 'command'
                or step.capture_vault_id is not None
                or re.fullmatch(r'[A-Za-z][A-Za-z0-9_]{0,63}', step.capture_controller) is None):
            raise ValueError('controller capture requires a nonprivate protected command record')
        if isinstance(step.payload_from, RetireController) and step.trigger != 'command':
            raise ValueError('controller retirement is a protected command only')
        if step.capture_vault_id is not None and step.private:
            raise ValueError('private prompts cannot capture vault metadata')
        if (step.until is None) != (step.poll is None):
            raise ValueError('incomplete protected command poll')
        if step.until is not None and (not step.until or not step.poll
                or step.trigger != 'command' or step.private
                or step.secret_value is not None):
            raise ValueError('poll requires a nonprivate idempotent command probe')
        if step.poll_limit is not None and (type(step.poll_limit) is not int or step.poll_limit < 1 or step.poll is None):
            raise ValueError('poll budget requires a positive integer and a command probe')
        if step.readonly_navigation and (step.poll != b'vault status next\n' or step.until != b'more=false' or step.poll_limit is None):
            raise ValueError('status navigation requires literal read-only next and a finite page budget')


def poll_payload(step, attempts):
    if step.poll_limit is not None and attempts >= step.poll_limit:
        raise ValueError('protected command poll budget exhausted')
    return step.poll


SUPPORTED_PROFILES = ('authenticated-runtime', 'launcher-reply-loss-probe', 'bootstrap-failure-probe', 'development-observation-probe', 'development-pressure-probe')


def prompt_mismatch(frame, expected):
    """Only trusted prompt kind/sequence, never application text or input."""
    def known(kind):
        return isinstance(kind, str) and (kind == 'command' or re.fullmatch(r'auth:[1-9]', kind) is not None)
    if (frame is None or not known(expected) or not known(frame[0])
            or type(frame[1]) is not int or not 0 < frame[1] <= (1 << 64) - 1
            or frame[0] == expected):
        return None
    return f'protected console unexpected prompt kind={frame[0]} sequence={frame[1]} expected={expected}'


def run(image, output, steps, cpus=1, accelerator='kvm', timeout=300, entropy='host', memory='512M',
        expected_profile='authenticated-runtime'):
    if expected_profile not in SUPPORTED_PROFILES:
        raise ValueError('unsupported protected console profile')
    validate_steps(steps)
    interactive = steps is None
    if steps == []:
        raise ValueError('empty authentication scenario')
    image, output = Path(image).resolve(), Path(output)
    output.mkdir(parents=True, exist_ok=False)
    raw, tail, segment = bytearray(), bytearray(), bytearray()
    with image.open("rb") as source:
        seed_digest = hashlib.file_digest(source,"sha256").hexdigest()
        source.seek(135168*512+232)
        expected_build=source.read(32).hex().encode()
    current, auth_sequence, command_sequence = 0, 0, 0
    records = []
    captures = {}
    development_ends = DevelopmentEnds()
    polls = 0
    with ProtectedInput(sys.stdin, enabled=interactive) as operator, ProtectedDisplay(sys.stdout, enabled=interactive) as display, tempfile.TemporaryDirectory(prefix='pingu-auth-') as name:
        temp = Path(name)
        shutil.copyfile(VARS, temp / 'vars.fd')
        for suffix in ('in', 'out'):
            os.mkfifo(temp / ('uart.' + suffix))
        tx = os.open(temp / 'uart.in', os.O_RDWR | os.O_NONBLOCK)
        rx = os.open(temp / 'uart.out', os.O_RDWR | os.O_NONBLOCK)
        argv = ['qemu-system-x86_64', '-machine', 'pc-q35-11.1,accel=' + accelerator,
                '-m', memory, '-smp', f'{cpus},sockets=1,cores={cpus},threads=1', '-cpu', 'qemu64,+topoext',
                '-drive', f'if=pflash,format=raw,readonly=on,file={CODE}',
                '-drive', f'if=pflash,format=raw,file={temp}/vars.fd',
                '-drive', f'if=none,id=osdisk,format=raw,file={image}',
                '-device', 'virtio-blk-pci,drive=osdisk',
                '-chardev', f'pipe,id=uart,path={temp}/uart', '-serial', 'chardev:uart',
                '-qmp', 'stdio', '-display', 'none', '-monitor', 'none', '-no-reboot']
        argv += devices(entropy, temp)
        started = time.monotonic()
        with (output / 'qemu.log').open('wb') as log:
            guest = subprocess.Popen(argv, stdin=subprocess.PIPE, stdout=subprocess.PIPE, stderr=log)
            peer, monitor = None, None
            try:
                peer = StalledEntropy(temp, guest) if entropy == 'stalled' else None
                monitor = Monitor(guest)
                while interactive or current < len(steps):
                    if not interactive and time.monotonic() - started > timeout:
                        raise ValueError(f'protected console deadline at step {current + 1}')
                    try:
                        chunk = os.read(rx, 65536)
                    except BlockingIOError:
                        chunk = b''
                    raw.extend(chunk)
                    tail.extend(chunk)
                    if peer:
                        peer.observe(raw)
                    monitor.drain()
                    while b'\n' in tail:
                        line, _, rest = tail.partition(b'\n')
                        tail[:] = rest
                        if line.startswith((b'PINGU-EARLY/1 ', b'PINGU-ROOT-SUBSCRIPTIONS/1 ', b'PINGU-PROTECTED-STARTUP/2 ', b'PINGU-BOOTSTRAP-CUTS/1 ')):
                            print(f'native console cpu={cpus} boot: ' + line.decode('ascii',errors='replace'), flush=True)
                        development_ends.observe(bytes(line))
                        decoded=decode_console(bytes(line))
                        segment.extend(decoded)
                        if interactive and decoded:
                            display.write(decoded)
                        if fatal_diagnostic(bytes(line)):
                            raise ValueError('fatal guest diagnostic')
                        frame = framed(line)
                        if frame:
                            kind, sequence = frame
                            previous = command_sequence if kind == 'command' else auth_sequence
                            if sequence != previous + 1:
                                raise ValueError('repeated/skipped trusted prompt')
                            if kind == 'command':
                                command_sequence = sequence
                            else:
                                auth_sequence = sequence
                        if interactive:
                            if frame:
                                operator.protect(frame[0] not in ('command','auth:8','auth:9'))
                                display.frame(frame[0])
                            continue
                        if current == len(steps):
                            continue
                        step = steps[current]
                        diagnostic = prompt_mismatch(frame, step.trigger)
                        if diagnostic is not None:
                            print(diagnostic, flush=True)
                        matched = (bool(development_ends.pending) if step.trigger == 'development-ended'
                                   else (frame and frame[0] == step.trigger) if isinstance(step.trigger, str)
                                   else step.trigger in segment)
                        if matched:
                            ended = development_ends.take() if step.trigger == 'development-ended' else None
                            if step.forbid is not None and step.forbid in segment:
                                raise ValueError(f'forbidden effect at step {current + 1}')
                            if step.expect not in segment:
                                raise ValueError(f'missing expected effect at step {current + 1}')
                            if step.output is not None:
                                match=re.fullmatch(rb'job: admitted; foreground monitored process=[0-9]+ job=[0-9]+\n(.*?)job: exit=0 resources=reclaimedpingu> ',segment,re.DOTALL)
                                if match is None or match[1]!=step.output:
                                    raise ValueError(f'wrong native stdout at step {current+1}')
                            if step.exit_status is not None:
                                statuses=re.findall(rb'job: exit=([0-9]+) resources=reclaimed',segment)
                                if statuses!=[str(step.exit_status).encode()]:
                                    raise ValueError(f'wrong native exit/reclamation at step {current+1}')
                            if step.until is not None and step.until not in segment:
                                query = poll_payload(step, polls)
                                if os.write(tx, query) != len(query):
                                    raise ValueError('partial protected command poll')
                                polls += 1
                                segment.clear()
                                continue
                            if step.capture_vault_id is not None:
                                name, pattern = step.capture_vault_id
                                values = re.findall(pattern, segment)
                                if len(values) != 1 or not isinstance(values[0], bytes) or re.fullmatch(rb'[0-9a-f]{32}', values[0]) is None:
                                    raise ValueError('missing or ambiguous public vault metadata')
                                captures[name] = values[0]
                            if step.capture_controller is not None:
                                if step.capture_controller in captures:
                                    raise ValueError('duplicate protected controller capture name')
                                captures[step.capture_controller] = capture_controller_application(segment)
                            payload = step.payload_from(captures) if step.payload_from is not None else step.payload
                            if payload and os.write(tx, payload) != len(payload):
                                raise ValueError('partial protected input injection')
                            records.append({'step': current + 1, 'label': step.label,
                                            'private_input': step.private,
                                            'prompt': frame[0] if frame else 'observable output'})
                            if ended is not None:
                                records[-1]['development_end'] = ended
                            if step.until is not None:
                                records[-1]['poll_attempts'] = polls
                            polls = 0
                            print(f'protected console cpu={cpus} step={current + 1} {step.label}', flush=True)
                            segment.clear()
                            current += 1
                    if interactive and select.select([sys.stdin],[],[],0)[0]:
                        data=operator.read()
                        if not data:
                            break
                        if len(data)>4096 or os.write(tx,data)!=len(data):
                            raise ValueError('oversized or partial native input')
                    if guest.poll() is not None:
                        raise ValueError('guest exited before protected scenario completed')
                    time.sleep(.01)
                if b'EXPLICIT ENGINEERING CONTROL IMAGE' in decode_console(bytes(raw)):
                    raise ValueError('authenticated image exposed engineering control')
                for step in steps or []:
                    if step.private and step.payload:
                        password = step.secret_value if step.secret_value is not None else step.payload.rstrip(b'\r\n')
                        if len(password) >= 8 and (password in raw or password.hex().encode() in raw):
                            raise ValueError('private prompt input was disclosed in guest output')
                if not interactive:
                    boots=[line for line in bytes(raw).splitlines() if line.startswith(b'PINGU-INIT-BOOT/1 ')]
                    if len(boots)!=1:
                        raise ValueError('missing or repeated authenticated init boot identity')
                    fields=dict(item.split(b'=',1) for item in boots[0].split()[1:])
                    if fields.get(b'profile')!=expected_profile.encode() or fields.get(b'cpus')!=str(cpus).encode() or fields.get(b'build')!=expected_build:
                        raise ValueError('wrong authenticated native profile or CPU identity')
                result = {'result': 'operator session ended' if interactive else 'pass', 'cpus': cpus, 'profile': expected_profile, 'steps': records,
                          'seed_disk_sha256_before_boot': seed_digest, 'entropy': entropy, 'memory': memory,
                          'accelerator': accelerator, 'machine': argv[2],
                          'cpu_model': argv[argv.index('-cpu') + 1],
                          'cpu_topology': argv[argv.index('-smp') + 1],
                          'auth_prompts': auth_sequence, 'command_prompts': command_sequence,
                          'development_ends': development_ends.records}
                (output / 'results.json').write_text(json.dumps(result, indent=2) + '\n')
                return result
            except Exception as error:
                (output / 'failure.json').write_text(json.dumps({'error': str(error), 'steps': records}, indent=2) + '\n')
                raise
            finally:
                if guest.poll() is None:
                    guest.terminate()
                    try:
                        guest.wait(timeout=3)
                    except subprocess.TimeoutExpired:
                        guest.kill()
                        guest.wait()
                try:
                    raw.extend(os.read(rx, 65536))
                except BlockingIOError:
                    pass
                # Refuse evidence containing private input; never write it even
                # on a failed native negative test.
                secrets = [s.secret_value if s.secret_value is not None else s.payload.rstrip(b'\r\n') for s in steps or [] if s.private and len(s.payload) >= 8]
                disclosed = any(s in raw or s.hex().encode() in raw for s in secrets)
                if not disclosed:
                    (output / 'serial.log').write_bytes(raw)
                    (output / 'console.log').write_bytes(decode_console(bytes(raw)))
                else:
                    (output / 'disclosure.json').write_text('{"private_input_disclosed":true}\n')
                if monitor:
                    monitor.drain()
                    (output / 'qmp.json').write_text(json.dumps(monitor.records, indent=2) + '\n')
                    monitor.close()
                if peer:
                    peer.close()
                for pipe in (guest.stdin, guest.stdout):
                    if pipe:
                        pipe.close()
                os.close(tx)
                os.close(rx)
