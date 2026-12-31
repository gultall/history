// mlibc has blocking pipes but no poll yet. Drain both concurrently so a
// child can fill either pipe without blocking on the other.
pub fn read_output(
    out: ChildPipe,
    stdout: &mut Vec<u8>,
    err: ChildPipe,
    stderr: &mut Vec<u8>,
) -> io::Result<()> {
    crate::thread::scope(|scope| {
        let reader =
            crate::thread::Builder::new().spawn_scoped(scope, move || err.read_to_end(stderr))?;
        let result = out.read_to_end(stdout);
        drop(out);
        reader.join().unwrap()?;
        result.map(drop)
    })
}
