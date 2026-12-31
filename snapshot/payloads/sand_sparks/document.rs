//! Native file dialogs and publication of a complete world snapshot.
use super::{
    Request, Window,
    world::{SAVE_BYTES, World},
};
use crate::{
    buffer::Buffer,
    desktop::{Handle, Result, status},
    desktop_client::Client,
    fs, staged_file,
    ui_dialogs::{self, Mode, Picker},
};
use gultall_syscall as p;
use gultall_text::Font;

const FORMAT: &str = "Sand & Sparks worlds (*.sparks)";
const FILTERS: &[gultall_ui::Filter] = &[gultall_ui::Filter {
    label: FORMAT,
    extensions: &[b"sparks"],
}];

impl Request {
    pub(super) fn title(self) -> &'static str {
        match self {
            Self::Open => "Open World",
            Self::Save => "Save World",
        }
    }
}

pub(super) fn path(input: &[u8], home: Option<&[u8]>) -> Result<Buffer<u8>> {
    if input.is_empty() {
        return Err(-22);
    }
    let mut path = Buffer::new();
    if input.starts_with(b"/") {
        path.append(input)?;
    } else if let Some(rest) = input.strip_prefix(b"~/") {
        path.append(home.ok_or(-2)?)?;
        path.append(b"/")?;
        path.append(rest)?;
    } else {
        path = fs::current_directory()?;
        if !path.ends_with(b"/") {
            path.append(b"/")?;
        }
        path.append(input)?;
    }
    Ok(path)
}

pub(super) fn load(path: &[u8], world: &mut World) -> Result<()> {
    let file = fs::open(path, p::FS_REGULAR, p::FS_READ | p::FS_METADATA, None)?;
    let bytes = fs::read_regular_bytes_limited(&file, SAVE_BYTES as u64)
        .map_err(|error| if error == -27 { -74 } else { error })?;
    if !world.decode(&bytes) {
        return Err(-74);
    }
    Ok(())
}

fn write(file: &Handle, mut data: &[u8]) -> Result<()> {
    let mut offset = 0;
    while !data.is_empty() {
        let desc = p::FsIoDesc {
            size: size_of::<p::FsIoDesc>() as u64,
            version: 1,
            flags: 0,
            handle: file.0,
            offset,
            buffer: data.as_ptr() as u64,
            bytes: data.len() as u64,
        };
        // SAFETY: the descriptor, live handle, and counted input stay resident.
        let written = status(unsafe { p::fs_write(&desc as *const _ as u64) })? as usize;
        if !(1..=data.len()).contains(&written) {
            return Err(-5);
        }
        offset += written as u64;
        data = &data[written..];
    }
    Ok(())
}

fn save(path: &[u8], world: &World, destination: Option<&Handle>) -> Result<()> {
    let mut bytes = [0; SAVE_BYTES];
    world.encode(&mut bytes);
    let Some(destination) = destination else {
        let file = fs::open(path, p::FS_CREATE, p::FS_WRITE | p::FS_METADATA, None)?;
        let result = write(&file, &bytes).and_then(|()| match status(p::fsync(file.0)) {
            Ok(_) | Err(-95) => Ok(()),
            Err(error) => Err(error),
        });
        if result.is_err() {
            staged_file::remove_created(&file, path);
        }
        return result;
    };

    // Pin the file selected before overwrite confirmation and publish a
    // complete replacement only if that entry still names the same inode.
    let target = fs::stat(destination)?;
    let staged = staged_file::stage(staged_file::parent(path))?;
    let source = fs::stat(&staged.file)?;
    write(&staged.file, &bytes)?;
    status(p::fsync(staged.file.0))?;
    let rename = p::FsRenameExpectedDesc {
        size: size_of::<p::FsRenameExpectedDesc>() as u64,
        version: 2,
        flags: p::FS_RENAME_MATCH_SOURCE | p::FS_RENAME_MATCH_DEST | p::FS_RENAME_PRESERVE_DEST_ACL,
        old_path: staged.path.as_ptr() as u64,
        old_path_bytes: staged.path.len() as u64,
        new_path: path.as_ptr() as u64,
        new_path_bytes: path.len() as u64,
        expected_source_instance: source.instance,
        expected_source_inode: source.inode,
        expected_dest_instance: target.instance,
        expected_dest_inode: target.inode,
    };
    // SAFETY: both inode handles and both counted paths remain live.
    status(unsafe { p::fs_rename(&rename as *const _ as u64) })?;
    staged.published();
    Ok(())
}

pub(super) fn dialog(
    client: &Client<Window>,
    font: &mut Font,
    home: Option<&[u8]>,
    request: Request,
) -> Result<()> {
    let mut last_path = Buffer::new();
    last_path.append(&client.state.borrow().path)?;
    let (directory, name) = ui_dialogs::split(&last_path);
    match request {
        Request::Open => {
            if let Some(selection) = ui_dialogs::pick(
                client,
                font,
                request.title(),
                Mode::OpenFiltered(FILTERS),
                home,
                directory,
                b"",
            )? {
                client
                    .state
                    .borrow_mut()
                    .open(path(selection.path(), home)?)?;
            }
        }
        Request::Save => {
            let name = if name.is_empty() {
                b"Untitled.sparks"
            } else {
                name
            };
            let picker = Picker::new(
                request.title(),
                Mode::Save(FORMAT, "sparks"),
                home,
                directory,
                name,
                ui_dialogs::lease(client),
            )?;
            if let Some((selection, destination)) =
                ui_dialogs::pick_prepared(client, font, picker, |path| {
                    fs::open(
                        path,
                        p::FS_REGULAR | p::FS_NOFOLLOW,
                        p::FS_WRITE | p::FS_METADATA,
                        None,
                    )
                    .map(Some)
                })?
            {
                let path = path(selection.path(), home)?;
                let mut window = client.state.borrow_mut();
                save(&path, &window.world, destination.as_ref())?;
                window.path = path;
                window.note = Some("World saved.");
                window.dirty = true;
            }
        }
    }
    Ok(())
}
