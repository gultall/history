//! Private account-management operations and snapshot layout shared by init
//! and User Manager. Snapshots contain public metadata only.

pub const RESET_PASSWORD: u8 = 24;
pub const REQUIRE_PASSWORD_CHANGE: u8 = 25;
pub const SNAPSHOT: u8 = 26;
pub const SET_FULL_NAME: u8 = 27;
pub const ADD_MEMBERSHIP: u8 = 28;
pub const REMOVE_MEMBERSHIP: u8 = 29;

pub const HEADER_BYTES: usize = 16;
pub const USER_BYTES: usize = 120;
pub const TAG_BYTES: usize = 48;
pub const MEMBERSHIP_BYTES: usize = 32;
pub const FULL_NAME_BYTES: usize = 64;
pub const ENABLED: u8 = 1;
pub const OWNER: u8 = 2;
pub const ADMIN: u8 = 4;
pub const NEEDS_PASSWORD: u8 = 8;
pub const AUTOMATIC: u8 = 16;
pub const HOME: u8 = 32;
