//! Construction and VFS admission of position-independent executable images.

use super::{Executable, List, LoadError, Node, Revalidation, Source};
use crate::{
    filesystem::{self, Context},
    fs_ref::Strong,
    heap::{Owned, Segmented},
    login::Subject,
    memory::{ImageAdmission, ImageBacking, Space},
    vfs::{AccessContext, FsError, Kind, Location},
};
use gultall_core::{
    Error, PAGE,
    elf::{
        self,
        dynamic::{self, Layout, Role},
    },
    user_range,
};

const AT_GULTALL_STARTUP: u64 = 0x504f0001;
const AT_GULTALL_EXEC_BIAS: u64 = 0x504f0002;
const IMAGE_RESULT_BYTES: u64 = 104;

pub(crate) fn is_dynamic(source: Source<'_>) -> Result<bool, LoadError> {
    dynamic::is_dynamic(source.len(), |offset, bytes| source.read(offset, bytes))
}

pub(crate) struct Image {
    role: Role,
    layout: Layout,
    loads: List,
    location: Location,
    backing: ImageBacking,
}

impl Image {
    fn checked(location: Location, backing: ImageBacking, role: Role) -> Result<Self, LoadError> {
        let source = match &backing {
            ImageBacking::Snapshot(snapshot) => Source::Snapshot(snapshot),
            ImageBacking::Staged(bytes) => Source::Staged(bytes),
        };
        let mut loads = List::new();
        let layout = dynamic::scan(
            source.len(),
            |at, dst| source.read(at, dst),
            role,
            |segment| {
                let node = Owned::new(Node {
                    segment,
                    next: loads.head.take(),
                })
                .map_err(LoadError::Allocation)?;
                loads.head = Some(node);
                Ok(())
            },
        )?;
        loads.sort(false);
        let mut previous_end = 0;
        let mut next = loads.head.as_deref();
        while let Some(node) = next {
            if node.segment.start() < previous_end {
                return Err(elf::Error::Malformed.into());
            }
            previous_end = node.segment.end();
            next = node.next.as_deref();
        }
        Ok(Self {
            role,
            layout,
            loads,
            location,
            backing,
        })
    }

    fn open(
        ctx: &Context,
        access: &AccessContext,
        protection: Option<&Subject>,
        path: &(impl crate::fs_bytes::Bytes + ?Sized),
    ) -> Result<(Location, ImageBacking, Option<Revalidation>), LoadError> {
        let mut revisions = None;
        let location = if let Some(subject) = protection {
            if path.len() == 0 || path.byte(0) != b'/' {
                return Err(LoadError::Filesystem(FsError::Invalid));
            }
            if !subject.active() {
                return Err(LoadError::Filesystem(FsError::AccessDenied));
            }
            let mut proof =
                Revalidation::new(ctx, false).map_err(|_| LoadError::Filesystem(FsError::Busy))?;
            let caller = AccessContext::Authenticated(subject.clone());
            let location = ctx.namespace.resolve_observed(
                access,
                &ctx.snapshot(),
                path,
                true,
                |parent, entry| {
                    proof.observe(parent.witness_instance()?)?;
                    parent.binding_id()?;
                    if let Some(entry) = entry {
                        proof.observe(entry.witness_instance()?)?;
                        entry.binding_id()?;
                        parent.protect_binding(&caller, entry)?;
                    }
                    Ok(())
                },
            )?;
            proof.observe(location.witness_instance()?)?;
            location.binding_id()?;
            location.protect_executable(&caller)?;
            revisions = Some(proof);
            location
        } else {
            super::resolve(ctx, access, path)?
        };
        if location.kind() != Kind::File {
            return Err(LoadError::Filesystem(FsError::Invalid));
        }
        let backing = match location.accept_executable(access)? {
            Ok(snapshot) => ImageBacking::Snapshot(snapshot),
            Err(bytes) => ImageBacking::Staged(Strong::new(bytes).map_err(LoadError::Allocation)?),
        };
        Ok((location, backing, revisions))
    }

    pub(super) fn from_executable(
        location: Location,
        executable: Executable,
        role: Role,
    ) -> Result<Self, LoadError> {
        let backing = match executable {
            Executable::Snapshot(snapshot) => ImageBacking::Snapshot(snapshot),
            Executable::Staged(bytes) => {
                ImageBacking::Staged(Strong::new(bytes).map_err(LoadError::Allocation)?)
            }
        };
        Self::checked(location, backing, role)
    }

    fn span(&self) -> u64 {
        self.layout.end - self.layout.start
    }

    fn admission(self, base: u64, runtime: bool) -> (ImageAdmission, List) {
        let length = self.span();
        let bias = base - self.layout.start;
        let relro = self
            .layout
            .relro
            .map(|(start, end)| (start + bias, end + bias));
        let admission = ImageAdmission {
            module_bias: (self.role != Role::Main).then_some(bias),
            location: self.location,
            backing: self.backing,
            base,
            length,
            relro,
            runtime,
        };
        let mut loads = self.loads;
        let mut next = loads.head.as_deref_mut();
        while let Some(node) = next {
            node.segment.address += bias;
            next = node.next.as_deref_mut();
        }
        (admission, loads)
    }

    fn install(self, space: &mut Space) -> Result<u64, Error> {
        let base = space
            .initial_image_placement(
                self.layout.start,
                self.span(),
                self.layout.alignment,
                self.layout.start % self.layout.alignment,
                self.layout.start,
                false,
            )
            .map_err(|_| Error::Exhausted)?;
        let bias = base
            .checked_sub(self.layout.start)
            .ok_or(Error::Exhausted)?;
        let (admission, loads) = self.admission(base, false);
        space.install_image(
            admission,
            core::iter::successors(loads.head.as_deref(), |n| n.next.as_deref()).map(|n| n.segment),
        )?;
        Ok(bias)
    }
}

pub(crate) struct Program {
    main: Image,
    interpreter: Image,
    path: Segmented,
    pub(crate) protection: Option<Subject>,
}

pub(crate) struct Entry {
    main: Layout,
    main_identity: (u64, u64),
    interpreter_identity: (u64, u64),
    pub(crate) main_bias: u64,
    interpreter_bias: u64,
    pub(crate) pc: u64,
    stack: (u64, u64),
    path: Segmented,
    secure: bool,
}

impl Program {
    pub(crate) fn prepare(
        ctx: &Context,
        access: &AccessContext,
        protection: Option<Subject>,
        location: Location,
        executable: Executable,
    ) -> Result<Self, LoadError> {
        let path = ctx.namespace.admitted_image_path(&location)?;
        let main = Image::from_executable(location, executable, Role::Main)?;
        let (loader, backing, proof) =
            Image::open(ctx, access, protection.as_ref(), dynamic::INTERPRETER)?;
        let interpreter = Image::checked(loader, backing, Role::Interpreter)?;
        let _pins = proof
            .as_ref()
            .map(|proof| proof.pin(ctx))
            .transpose()
            .map_err(|_| LoadError::Filesystem(FsError::Busy))?;
        Ok(Self {
            main,
            interpreter,
            path,
            protection,
        })
    }

    pub(super) fn from_witness(
        main: &super::Image,
        interpreter: &super::Image,
        protection: Option<Subject>,
    ) -> Result<Self, LoadError> {
        let mut path = Segmented::new(main.location.len()).map_err(LoadError::Allocation)?;
        let mut at = 0;
        for bytes in main.location.segments() {
            path.write(at, bytes).map_err(LoadError::Allocation)?;
            at += bytes.len();
        }
        let main = Image::checked(
            main.source_location.clone(),
            ImageBacking::Staged(main.bytes.clone()),
            Role::Main,
        )?;
        let interpreter = Image::checked(
            interpreter.source_location.clone(),
            ImageBacking::Staged(interpreter.bytes.clone()),
            Role::Interpreter,
        )?;
        Ok(Self {
            main,
            interpreter,
            path,
            protection,
        })
    }

    pub(crate) fn crash_image(&self) -> crate::crash::Image {
        let source = match &self.main.backing {
            ImageBacking::Snapshot(snapshot) => Source::Snapshot(snapshot),
            ImageBacking::Staged(bytes) => Source::Staged(bytes),
        };
        crate::crash::Image::new(self.main.location.crash_path(), source)
    }

    pub(crate) fn install(self, space: &mut Space) -> Result<Entry, Error> {
        let Self {
            main,
            interpreter,
            path,
            protection,
        } = self;
        let stack = space.dynamic_stack(main.layout.stack_size.unwrap_or(0).max(64 * 1024))?;
        let main_identity = main.location.identity();
        let interpreter_identity = interpreter.location.identity();
        let main_layout = main.layout;
        let interpreter_entry = interpreter.layout.entry;
        let main_bias = main.install(space)?;
        let interpreter_bias = interpreter.install(space)?;
        let secure = protection.is_some();
        space.image_protection = protection;
        Ok(Entry {
            main: main_layout,
            main_identity,
            interpreter_identity,
            main_bias,
            interpreter_bias,
            pc: interpreter_entry + interpreter_bias,
            stack,
            path,
            secure,
        })
    }
}

fn words_as_bytes(words: &[u64]) -> &[u8] {
    // SAFETY: u64 has no padding and the borrowed byte slice shares lifetime.
    unsafe { core::slice::from_raw_parts(words.as_ptr().cast(), core::mem::size_of_val(words)) }
}

impl Entry {
    /// Install the dynamic stack after native spawn has prepared its grant record.
    pub(crate) fn finish(
        self,
        space: &mut Space,
        native: u64,
        argc: u64,
        argv: u64,
        envc: u64,
        envp: u64,
    ) -> Result<u64, Error> {
        let words = [
            80,
            1,
            0,
            native,
            self.main_identity.0,
            self.main_identity.1,
            self.interpreter_identity.0,
            self.interpreter_identity.1,
            self.stack.0,
            self.stack.1,
        ];
        let metadata_bytes = 96u64
            .checked_add(self.path.len() as u64)
            .and_then(|bytes| bytes.checked_add(1))
            .ok_or(Error::Exhausted)?;
        let metadata = space.initial_readonly_region(metadata_bytes)?;
        let path = metadata + 96;
        // SAFETY: startup metadata has private allocated backing and is unpublished.
        unsafe {
            space.private_write(metadata, words_as_bytes(&words));
            let mut at = path;
            for bytes in self.path.segments() {
                space.private_write(at, bytes);
                at += bytes.len() as u64;
            }
        }
        let random = crate::arch::startup_entropy();
        let auxv = [
            3,
            self.main.phdr + self.main_bias,
            4,
            56,
            5,
            self.main.phnum as u64,
            6,
            PAGE,
            7,
            self.interpreter_bias,
            9,
            self.main.entry + self.main_bias,
            23,
            u64::from(self.secure),
            31,
            path,
            AT_GULTALL_STARTUP,
            metadata,
            AT_GULTALL_EXEC_BIAS,
            self.main_bias,
        ];
        let random_words = if random.is_some() { 2 } else { 0 };
        let vector_words = argc
            .checked_add(envc)
            .and_then(|count| count.checked_add(5 + auxv.len() as u64 + random_words))
            .ok_or(Error::Exhausted)?;
        let vector_bytes = vector_words.checked_mul(8).ok_or(Error::Exhausted)?;
        let sp = (self.stack.0 + self.stack.1)
            .checked_sub(vector_bytes)
            .ok_or(Error::Exhausted)?
            & !15;
        if sp < self.stack.0 {
            return Err(Error::Exhausted);
        }
        space.initial_stack_write(sp, &argc.to_le_bytes())?;
        let mut at = sp + 8;
        let mut word = [0; 8];
        for (count, vector) in [(argc, argv), (envc, envp)] {
            for i in 0..count {
                space.initial_read(vector + i * 8, &mut word)?;
                space.initial_stack_write(at, &word)?;
                at += 8;
            }
            space.initial_stack_write(at, &[0; 8])?;
            at += 8;
        }
        space.initial_stack_write(at, words_as_bytes(&auxv))?;
        at += core::mem::size_of_val(&auxv) as u64;
        if let Some(bytes) = random {
            // SAFETY: entropy storage is reserved in the private metadata region.
            unsafe { space.private_write(metadata + 80, &bytes) };
            space.initial_stack_write(at, words_as_bytes(&[25, metadata + 80]))?;
            at += 16;
        }
        space.initial_stack_write(at, &[0; 16])?;
        Ok(sp)
    }
}

impl From<FsError> for LoadError {
    fn from(error: FsError) -> Self {
        Self::Filesystem(error)
    }
}

pub(crate) fn image_map(
    task: &crate::task::Task,
    path: u64,
    path_bytes: u64,
    hint: u64,
    placement: u64,
    output: u64,
    reserved: u64,
) -> Result<u64, i64> {
    if path_bytes == 0 || output & 7 != 0 || placement > 1 || reserved != 0 {
        return Err(-22);
    }
    user_range(path, path_bytes).map_err(filesystem::copy_error)?;
    user_range(output, IMAGE_RESULT_BYTES).map_err(filesystem::copy_error)?;
    let mut result = [0u64; 13];
    // SAFETY: the stack array is valid and the syscall continuation pins its Space.
    unsafe {
        task.space.copy_user(
            output,
            core::slice::from_raw_parts_mut(
                result.as_mut_ptr().cast(),
                IMAGE_RESULT_BYTES as usize,
            ),
        )
    }
    .map_err(filesystem::copy_error)?;
    if result[0] != IMAGE_RESULT_BYTES || result[1] != 1 || result[12] != 0 {
        return Err(-22);
    }
    let mut path_data = Segmented::new(path_bytes as usize).map_err(crate::process::errno)?;
    let mut copied = 0;
    for bytes in path_data.segments_mut() {
        // SAFETY: the kernel buffer is private and the current task pins its Space.
        unsafe { task.space.copy_user(path + copied, bytes) }.map_err(filesystem::copy_error)?;
        copied += bytes.len() as u64;
    }
    let ctx = task.space.fs.as_ref().ok_or(-22)?;
    let (location, backing, proof) = Image::open(
        ctx,
        &filesystem::access(task),
        task.space.image_protection.as_ref(),
        &path_data.cursor(),
    )
    .map_err(crate::process::load_errno)?;
    let name = ctx
        .namespace
        .admitted_image_path(&location)
        .map_err(filesystem::errno)?;
    let image =
        Image::checked(location, backing, Role::Library).map_err(crate::process::load_errno)?;
    let name_bytes = name.len() as u64 + 1;
    if name_bytes > result[11] {
        return Err(-34);
    }
    let name_output = result[10];
    user_range(name_output, name_bytes).map_err(filesystem::copy_error)?;
    let overlap = |a: u64, a_end: u64, b: u64, b_end: u64| a < b_end && b < a_end;
    if overlap(
        output,
        output + IMAGE_RESULT_BYTES,
        name_output,
        name_output + name_bytes,
    ) {
        return Err(-22);
    }
    let output_conflict = |base, end| {
        overlap(base, end, output, output + IMAGE_RESULT_BYTES)
            || overlap(base, end, name_output, name_output + name_bytes)
    };
    if placement == 1
        && hint
            .checked_add(image.span())
            .is_some_and(|end| output_conflict(hint, end))
    {
        return Err(-22);
    }
    let layout = image.layout;
    let span = image.span();
    let (admission, mut loads) = image.admission(layout.start, true);
    let identity = admission.location.identity();
    let mut pin = admission.pin().map_err(crate::process::errno)?;
    task.space
        .prefault_writable(output, IMAGE_RESULT_BYTES)
        .map_err(filesystem::copy_error)?;
    task.space
        .prefault_writable(name_output, name_bytes)
        .map_err(filesystem::copy_error)?;
    let vm = task.space.resident().map_err(filesystem::copy_error)?;
    vm.writable_now(output, IMAGE_RESULT_BYTES)
        .map_err(filesystem::copy_error)?;
    vm.writable_now(name_output, name_bytes)
        .map_err(filesystem::copy_error)?;
    let base = vm.image_placement(
        hint,
        span,
        layout.alignment,
        layout.start % layout.alignment,
        layout.start,
        placement == 1,
    )?;
    if output_conflict(base, base + span) {
        return Err(-22);
    }
    let bias = base.checked_sub(layout.start).ok_or(-12)?;
    let admission = pin.get_mut().expect("unpublished image pin");
    admission.base = base;
    admission.module_bias = Some(bias);
    admission.relro = layout.relro.map(|(start, end)| (start + bias, end + bias));
    let mut next = loads.head.as_deref_mut();
    while let Some(node) = next {
        node.segment.address += bias;
        next = node.next.as_deref_mut();
    }
    let _pins = proof.as_ref().map(|proof| proof.pin(ctx)).transpose()?;
    vm.install_image(
        &pin,
        core::iter::successors(loads.head.as_deref(), |n| n.next.as_deref()).map(|n| n.segment),
    )
    .map_err(crate::process::errno)?;
    result[2..10].copy_from_slice(&[
        base,
        span,
        bias,
        layout.phdr + bias,
        layout.phnum as u64,
        56,
        identity.0,
        identity.1,
    ]);
    result[12] = name_bytes - 1;
    vm.write(output, words_as_bytes(&result))
        .expect("pinned result");
    let mut at = name_output;
    for bytes in name.segments() {
        vm.write(at, bytes).expect("pinned path output");
        at += bytes.len() as u64;
    }
    vm.write(at, &[0]).expect("pinned path terminator");
    Ok(0)
}
