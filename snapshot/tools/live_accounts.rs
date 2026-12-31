//! Packaging helper for the public live-media account. The installed archive
//! and its data template are created independently by Bitblast.

#[path = "../core/src/account.rs"]
mod account;
#[path = "../core/src/crc32c.rs"]
mod crc32c;

use account::{
    ADMIN_ID, ADMIN_NAME, ARGON2_LANES, ARGON2_MEMORY_KIB, ARGON2_PASSES, Account,
    FIRST_ORDINARY_ID, Header, Home, Verifier,
};
use std::{
    env,
    io::{self, Write},
};

unsafe extern "C" {
    fn argon2id_hash_raw(
        passes: u32,
        memory: u32,
        lanes: u32,
        password: *const u8,
        password_len: usize,
        salt: *const u8,
        salt_len: usize,
        hash: *mut u8,
        hash_len: usize,
    ) -> i32;
}

fn bytes<const N: usize>(text: &str) -> [u8; N] {
    assert_eq!(text.len(), N * 2);
    let mut result = [0; N];
    for (at, byte) in result.iter_mut().enumerate() {
        *byte = u8::from_str_radix(&text[at * 2..at * 2 + 2], 16).expect("hex input");
    }
    result
}

fn main() -> io::Result<()> {
    let args: Vec<String> = env::args().skip(1).collect();
    assert_eq!(args.len(), 8);
    let partition = bytes(&args[0]);
    let home = Home {
        inode: args[1].parse().expect("home inode"),
        generation: args[2].parse().expect("home generation"),
    };
    let salt = bytes::<16>(&args[3]);
    let password = b"password";
    let mut hash = [0; 32];
    // SAFETY: all input and output ranges are fixed arrays, disjoint and live
    // through the synchronous call to the vendored Argon2 implementation.
    let result = unsafe {
        argon2id_hash_raw(
            ARGON2_PASSES,
            ARGON2_MEMORY_KIB,
            ARGON2_LANES,
            password.as_ptr(),
            password.len(),
            salt.as_ptr(),
            salt.len(),
            hash.as_mut_ptr(),
            hash.len(),
        )
    };
    assert_eq!(result, 0, "Argon2id live verifier");
    let header = Header {
        partition,
        owner: FIRST_ORDINARY_ID,
        count: 2,
        provisioning: account::Provisioning::ReadyV1,
    };
    let disabled = Account {
        name: ADMIN_NAME,
        id: ADMIN_ID,
        uuid: bytes(&args[4]),
        enabled: false,
        must_change_password: false,
        home: Some(Home {
            inode: args[6].parse().expect("Administrator home inode"),
            generation: args[7].parse().expect("Administrator home generation"),
        }),
        verifier: None,
    };
    let live = Account {
        name: b"user",
        id: FIRST_ORDINARY_ID,
        uuid: bytes(&args[5]),
        enabled: true,
        must_change_password: false,
        home: Some(home),
        verifier: Some(Verifier {
            salt: &salt,
            hash: &hash,
        }),
    };
    let mut out = io::stdout().lock();
    let mut header_bytes = [0; account::HEADER_BYTES];
    out.write_all(
        header
            .encode(&mut header_bytes)
            .expect("live account database header"),
    )?;
    out.write_all(&disabled.encode().expect("disabled administrator record"))?;
    out.write_all(&live.encode().expect("live account record"))
}
