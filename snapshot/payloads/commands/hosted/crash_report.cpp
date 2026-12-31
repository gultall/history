// Post-mortem only. Use the same immutable byte buffer for SHA-256, ELF
// admission and DWARF, even if the user replaces the executable mid-report.
#include <llvm/DebugInfo/DWARF/DWARFContext.h>
#include <llvm/Object/ObjectFile.h>
#include <llvm/Support/JSON.h>
#include <llvm/Support/Format.h>
#include <llvm/Support/MemoryBuffer.h>
#include <llvm/Support/SHA256.h>
#include <llvm/Support/raw_ostream.h>
#include <cstdio>
#include "../../lib/ui.h"

#include "crash_notice.h"

using namespace llvm;

static int fail(StringRef message) {
    errs() << "crash-report: " << message << "\n";
    return 1;
}

static const char *resolve(MemoryBufferRef image, uint64_t address, uint64_t bias, raw_ostream &out) {
    auto file = object::ObjectFile::createObjectFile(image);
    if (!file) {
        consumeError(file.takeError());
        return "invalid object file";
    }
    if (address < bias) return "instruction outside ELF";
    auto pc = address - bias;
    for (const auto &section : (*file)->sections()) {
        if (!section.isText() || pc < section.getAddress() ||
            pc - section.getAddress() >= section.getSize()) continue;
        auto debug = DWARFContext::create(**file);
        auto info = debug->getLineInfoForAddress({pc, section.getIndex()},
            {DILineInfoSpecifier::FileLineInfoKind::AbsoluteFilePath, DINameKind::LinkageName});
        if (!info || !info->Line || info->FunctionName == DILineInfo::BadString ||
            info->FileName == DILineInfo::BadString) return "no source location (build with -g)";
        out << info->FunctionName << " at " << info->FileName << ":" << info->Line << "\n";
        return nullptr;
    }
    return "instruction outside ELF text";
}

struct Notice {
    const crash_info &fault;
    StringRef path, module;
    std::string body;
};

// Paths and DWARF strings may contain arbitrary bytes. Avoid control
// characters in the dialog while preserving valid UTF-8.
static std::string printable(StringRef raw) {
    auto text = json::fixUTF8(raw);
    for (char &c : text)
        if (static_cast<unsigned char>(c) < 32 || c == 127) c = ' ';
    return text;
}

static const char *symbolize(const Notice &n, raw_ostream &out) {
    bool module = !n.module.empty();
    if (module ? n.fault.module_truncated : n.fault.truncated)
        return "The recorded image path was truncated.";
    auto bytes = MemoryBuffer::getFileAsStream(module ? n.module : n.path);
    if (!bytes) return "The executable could not be read.";
    auto image = (*bytes)->getMemBufferRef();
    auto hash = SHA256::hash(arrayRefFromStringRef(image.getBuffer()));
    if (ArrayRef<uint8_t>(hash) != ArrayRef<uint8_t>(n.fault.digest, 32)) return "The image has changed since the crash.";
    return resolve(image, n.fault.pc, n.fault.bias, out);
}

static gultall_ui_span_v1 span(const std::string &str) {
    return {reinterpret_cast<const uint8_t *>(str.data()), str.size()};
}

static gultall_ui_span_v1 details(void *context) {
    auto &n = *static_cast<Notice *>(context);
    std::string location;
    raw_string_ostream source(location);
    auto error = symbolize(n, source);
    raw_string_ostream out(n.body);
    const auto &f = n.fault;
    auto hex = [](uint64_t value) { return format_hex_no_prefix(value, 16, true); };
    out << (f.reason == 2 ? "Out of memory during a page fault" :
            f.reason == 3 ? "Invalid return to user mode" :
            f.vector == 6 ? "Invalid instruction" : f.vector == 14 ? "Page fault" :
            f.vector == 0 ? "Divide error" : "Processor exception")
        << " (vector " << f.vector << ")\n";
    if (error) out << error;
    else out << printable(StringRef(location).rtrim());
    out << "\nProcess " << f.pid << "    Thread " << f.tid
        << "    Error 0x" << utohexstr(f.error);
    if (f.vector == 14)
        out << "\nFault address  0x" << hex(f.address);

    static const char *names[] = {"RAX", "RBX", "RCX", "RDX", "RSI", "RDI", "RBP", "RSP",
                                  "R8 ", "R9 ", "R10", "R11", "R12", "R13", "R14", "R15"};
    out << "\n\nRegisters\n";
    for (unsigned i = 0; i < 8; ++i)
        out << names[i] << "  " << hex(f.general[i]) << "    "
            << names[i + 8] << "     " << hex(f.general[i + 8]) << "\n";
    out << "RIP  " << hex(f.pc) << "    RFLAGS  " << hex(f.flags)
        << "\nCS   " << format_hex_no_prefix(f.cs, 4, true)
        << "                SS      " << format_hex_no_prefix(f.ss, 4, true)
        << "\n\nExecutable  " << (f.truncated ? "..." : "") << printable(n.path);
    if (!n.module.empty())
        out << "\nModule      " << (f.module_truncated ? "..." : "") << printable(n.module);
    out << "\nLoad bias   0x" << hex(f.bias)
        << (!n.module.empty() ? "\nModule SHA-256" : "\nExecutable SHA-256");
    auto hash = toHex(ArrayRef<uint8_t>(f.digest, 32), true);
    out << "\n" << hash.substr(0, 32) << "\n" << hash.substr(32);
    return span(n.body);
}

int show_notice(const crash_info *info) {
    Notice notice{*info, {reinterpret_cast<const char *>(info->path), info->length},
                  {reinterpret_cast<const char *>(info->module_path), info->module_length}, {}};
    auto name = printable(notice.path.rsplit('/').second);
    if (name.empty()) name = "Application";
    return gultall_ui_v1_crash(span(name), details, &notice);
}

int main(int argc, char **argv) {
    if (argc == 2 && StringRef(argv[1]) == "/etc/login.d/crash-notice") return watch_crashes();
    if (argc != 2) return fail("usage: crash-report ELF");
    auto bytes = MemoryBuffer::getFileAsStream(argv[1]);
    if (!bytes) return fail("cannot read ELF");
    auto image = (*bytes)->getMemBufferRef();
    auto hash = SHA256::hash(arrayRefFromStringRef(image.getBuffer()));
    auto digest = toHex(hash, true);
    FILE *history = fopen("/data/log/crashes.jsonl", "rb");

    char slot[2048];
    uint64_t latest = 0, address = 0, bias = 0, tid = 0, pid = 0;
    if (!history) {
        int match = personal_match(hash.data(), &pid, &tid, &address, &bias);
        if (match < 0) return fail("cannot read personal crash history");
        if (!match)
            return fail("no matching crash in this login");
    } else {
        while (fread(slot, 1, sizeof slot, history) == sizeof slot) {
            auto value = json::parse(StringRef(slot, sizeof slot));
            if (!value) {
                consumeError(value.takeError());
                continue;
            }
            auto *row = value->getAsObject();
            if (!row || row->getInteger("version") != 1) continue;
            bool module = row->getString("module_sha256").has_value();
            if (row->getString(module ? "module_sha256" : "sha256") != StringRef(digest)) continue;
            uint64_t sequence, pc, slide;
            auto thread = row->getInteger("tid");
            auto process = row->getInteger("pid");
            if (!thread || !process ||
                row->getString("sequence").value_or("").getAsInteger(16, sequence) ||
                row->getString("instruction").value_or("").getAsInteger(16, pc) ||
                row->getString(module ? "module_bias" : "load_bias").value_or("").getAsInteger(16, slide) ||
                sequence <= latest) continue;
            latest = sequence;
            address = pc;
            bias = slide;
            tid = *thread;
            pid = *process;
        }
        bool error = ferror(history);
        fclose(history);
        if (error) return fail("cannot read crash history");
        if (!latest) return fail("no crash with load information for this exact ELF");
    }
    outs() << "Process " << pid << ", thread " << tid << ", instruction 0x"
           << utohexstr(address) << ", load bias 0x" << utohexstr(bias) << "\n";
    if (auto message = resolve(image, address, bias, outs())) return fail(message);
    return 0;
}
