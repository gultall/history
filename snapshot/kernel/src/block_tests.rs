//! Real queue exercise. Each worker owns its stack-local destination. The host
//! prepares the disk independently and only observes the guest's comparisons.
use crate::{block, pci::Function, task};
use gultall_core::block::BlockError;
pub fn launch(f: Function) {
    use crate::virtio_blk::qualification::Scenario;
    let count = match Scenario::for_function(f) {
        Scenario::Resize | Scenario::MapFailure | Scenario::Activation | Scenario::Writable => 1,
        _ => 2,
    };
    for lane in 0..count {
        let worker = task::construct_worker_with_argument(
            probe as *const () as u64,
            (u64::from(f.0) << 1) | lane,
        )
        .expect("block fixture worker");
        // SAFETY: fully initialized, exclusively owned Ready worker.
        unsafe { task::publish_worker(worker) }
    }
}
extern "C" fn probe(argument: u64) -> ! {
    let f = Function((argument >> 1) as u32);
    let disk = block::lookup(f).expect("published fixture disk");
    let g = disk.geometry();
    let size = g.logical_size as usize;
    let mut bytes = [0u8; 8192];
    use crate::virtio_blk::qualification::{self, Scenario};
    let mode = Scenario::for_function(f);
    let lane = argument % 2;
    if mode == Scenario::Writable {
        assert_eq!(size, 4096);
        assert_eq!(g.blocks, 16);
        let first = g.blocks - 2;
        disk.read(first, &mut bytes).unwrap();
        verify(first * size as u64, &bytes);
        bytes[..size].fill(0x5a);
        bytes[size..].fill(0xa5);
        assert_eq!(
            disk.write(first, &bytes[..1]),
            Err(block::WriteError::NotSubmitted(BlockError::InvalidRange))
        );
        assert_eq!(
            disk.write(first + 1, &bytes),
            Err(block::WriteError::NotSubmitted(BlockError::InvalidRange))
        );
        disk.write(first, &bytes).unwrap();
        disk.flush().unwrap();
        bytes.fill(0);
        disk.read(first, &mut bytes).unwrap();
        assert!(bytes[..size].iter().all(|&byte| byte == 0x5a));
        assert!(bytes[size..].iter().all(|&byte| byte == 0xa5));
        crate::log!("M24 block write, flush and readback PASS\n");
        task::finish_worker();
    }
    if mode == Scenario::Wrap {
        for i in 0..32770 {
            let first = (2 * i + lane) % g.blocks;
            disk.read(first, &mut bytes[..size]).unwrap();
            verify(first * size as u64, &bytes[..size]);
        }
        qualification::wrap_done(f);
        task::finish_worker();
    }
    if mode != Scenario::Normal {
        let n = if mode == Scenario::Resize { 8192 } else { size };
        let result = disk.read(lane, &mut bytes[..n]);
        match mode {
            Scenario::Silent | Scenario::Quarantine => assert!(matches!(
                result,
                Err(BlockError::Cancelled | BlockError::DeviceLost)
            )),
            Scenario::Duplicate => assert!(matches!(result, Ok(()) | Err(BlockError::DeviceLost))),
            Scenario::Resize | Scenario::Advance | Scenario::BadLength => {
                assert_eq!(result, Err(BlockError::DeviceLost));
                assert_eq!(disk.read(0, &mut []), Err(BlockError::DeviceLost));
            }
            Scenario::Activation => {
                assert_eq!(g.blocks, 128);
                result.unwrap();
            }
            Scenario::Reorder => {
                result.unwrap();
                verify(lane * size as u64, &bytes[..n]);
                qualification::returned(f);
            }
            Scenario::MapFailure => {
                assert_eq!(result, Err(BlockError::Exhausted));
                qualification::mapping_rollback(f);
            }
            _ => panic!("fixture must not publish {:?}", mode),
        }
        if matches!(result, Err(BlockError::DeviceLost)) {
            let other = block::lookup(Function(0x7000)).expect("surviving disk");
            other
                .read(1, &mut bytes[..512])
                .expect("independent read after retirement");
            verify(512, &bytes[..512]);
        }
        crate::log!("M22 {:?} reader {} {:?} PASS\n", mode, lane, result);
        task::finish_worker()
    }
    for (block, len) in [(0, size), (1 + lane, 8192), (g.blocks - 1, size)] {
        disk.read(block, &mut bytes[..len]).expect("fixture read");
        verify(block * size as u64, &bytes[..len]);
    }
    assert_eq!(disk.read(g.blocks, &mut []), Ok(()));
    if f.0 == 0x7000 {
        assert_eq!(
            disk.write(0, &bytes[..size]),
            Err(block::WriteError::NotSubmitted(BlockError::ReadOnly))
        );
        assert_eq!(disk.flush(), Err(BlockError::ReadOnly));
    }
    assert_eq!(
        disk.read(g.blocks, &mut bytes[..size]),
        Err(BlockError::InvalidRange)
    );
    assert_eq!(disk.read(0, &mut bytes[..1]), Err(BlockError::InvalidRange));
    assert_eq!(
        disk.read(u64::MAX, &mut bytes[..size]),
        Err(BlockError::Overflow)
    );
    crate::log!(
        "M22 fixture PCI {:06x} logical={} lane={} PASS\n",
        f.0,
        g.logical_size,
        argument % 2
    );
    task::finish_worker()
}
fn verify(offset: u64, bytes: &[u8]) {
    for (i, &b) in bytes.iter().enumerate() {
        let pos = offset + i as u64;
        assert_eq!(b, ((pos / 512 + pos % 251) % 256) as u8);
    }
}
