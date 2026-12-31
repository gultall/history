use super::{Buffer, Result, Text, account, password};

const PASSWORD_BYTES: usize = 128;
const PASSWORD_MASK: &str = "●●●●●●●●●●●●●●●●●●●●●●●●●●●●●●●●";

struct Secret {
    bytes: [u8; PASSWORD_BYTES],
    len: usize,
}

impl Secret {
    const fn new() -> Self {
        Self {
            bytes: [0; PASSWORD_BYTES],
            len: 0,
        }
    }

    fn clear(&mut self) {
        password::erase(&mut self.bytes);
        self.len = 0;
    }
}

impl Drop for Secret {
    fn drop(&mut self) {
        self.clear();
    }
}

pub(super) struct Draft {
    pub name: Text<{ account::NAME_BYTES }>,
    pub id: u32,
    pub uuid: [u8; 16],
    pub salt: [u8; 16],
    pub hash: [u8; 32],
}

pub(super) struct Form {
    pub users: Buffer<Draft>,
    pub approved: bool,
    pub automatic: Option<usize>,
    pub selected: Option<usize>,
    pub choosing_automatic: bool,
    pub top: usize,
    pub field: usize,
    pub error: Option<&'static str>,
    pub name: Text<{ account::NAME_BYTES }>,
    password: Secret,
    confirm: Secret,
    revealed: [bool; 2],
    rejected: [usize; 3],
}

impl Form {
    pub fn new() -> Self {
        Self {
            users: Buffer::new(),
            approved: false,
            automatic: None,
            selected: None,
            choosing_automatic: false,
            top: 0,
            field: 0,
            error: None,
            name: Text::new(),
            password: Secret::new(),
            confirm: Secret::new(),
            revealed: [false; 2],
            rejected: [0; 3],
        }
    }

    pub fn edit(&mut self, code: u16, byte: Option<u8>) {
        if self.selected.is_some() || self.choosing_automatic {
            return;
        }
        self.error = None;
        let (bytes, used): (&mut [u8], &mut usize) = match self.field {
            0 => (&mut self.name.data, &mut self.name.len),
            1 => (&mut self.password.bytes, &mut self.password.len),
            _ => (&mut self.confirm.bytes, &mut self.confirm.len),
        };
        if code == 14 {
            if self.rejected[self.field] > 0 {
                self.rejected[self.field] -= 1;
            } else {
                *used = used.saturating_sub(1);
                password::erase(&mut bytes[*used..][..1]);
            }
        } else if let Some(byte) = byte {
            if let Some(place) = bytes.get_mut(*used) {
                *place = byte;
                *used += 1;
            } else {
                self.rejected[self.field] = self.rejected[self.field].saturating_add(1);
                self.error = Some(if self.field == 0 {
                    "Login name is too long"
                } else {
                    "Password is too long"
                });
            }
        }
    }

    pub fn password_visible(&self, field: usize) -> bool {
        self.revealed[field - 1]
    }

    pub fn toggle_password(&mut self, field: usize) {
        if self.selected.is_none() && !self.choosing_automatic {
            self.revealed[field - 1] = !self.password_visible(field);
        }
    }

    pub fn password_text(&self, field: usize) -> &str {
        let secret = if field == 1 {
            &self.password
        } else {
            &self.confirm
        };
        if self.password_visible(field) {
            // Account input is ASCII. Borrow the draft directly for drawing.
            core::str::from_utf8(&secret.bytes[..secret.len]).unwrap_or("")
        } else {
            &PASSWORD_MASK[..secret.len.min(PASSWORD_MASK.len() / 3) * 3]
        }
    }

    pub fn clear_form(&mut self) {
        self.password.clear();
        self.confirm.clear();
        self.name.len = 0;
        self.error = None;
        self.field = 0;
        self.revealed.fill(false);
        self.rejected.fill(0);
    }

    pub fn add(&mut self) -> Result<()> {
        if self.rejected.iter().any(|&count| count != 0) {
            self.error = Some("Correct the fields that exceed the input length limit");
            return Ok(());
        }
        if !account::ordinary_name(self.name.bytes()) {
            self.error = Some("Enter a lowercase login name beginning with a letter");
            return Ok(());
        }
        if self
            .users
            .iter()
            .any(|user| user.name.bytes() == self.name.bytes())
        {
            self.error = Some("That login name is already enrolled");
            return Ok(());
        }
        if self.password.len == 0
            || self.password.bytes[..self.password.len] != self.confirm.bytes[..self.confirm.len]
        {
            self.error = Some("Enter the same nonempty password twice");
            return Ok(());
        }
        self.confirm.clear();
        let result = (|| {
            let id = match self.users.last() {
                Some(user) => user.id.checked_add(1).ok_or(-75)?,
                None => account::FIRST_ORDINARY_ID,
            };
            self.users
                .reserve(self.users.len().checked_add(1).ok_or(-12)?)?;
            let uuid = password::uuid()?;
            if self.users.iter().any(|user| user.uuid == uuid) {
                return Err(-5);
            }
            let salt = password::salt()?;
            let hash = password::derive(&mut self.password.bytes[..self.password.len], &salt)?;
            self.users.push(Draft {
                name: self.name,
                id,
                uuid,
                salt,
                hash,
            });
            Ok(())
        })();
        self.clear_form();
        self.error = match result {
            Err(-95) => Some("This CPU cannot provide the required random salt"),
            Err(-5) => Some("Random generation failed. Enter the account again"),
            Err(-12) => Some("Insufficient memory to provision this account"),
            Err(error) => return Err(error),
            Ok(()) => None,
        };
        Ok(())
    }

    pub fn select(&mut self, index: usize) {
        if self.users.get(index).is_none() {
            return;
        }
        self.revealed.fill(false);
        if self.choosing_automatic {
            self.automatic = Some(index);
            self.choosing_automatic = false;
        } else {
            self.selected = Some(index);
        }
    }

    pub fn delete_selected(&mut self, rows: usize) {
        if self.choosing_automatic {
            return;
        }
        let Some(index) = self.selected else {
            return;
        };
        password::erase(&mut self.users[index].hash);
        self.users[index..].rotate_left(1);
        let _ = self.users.pop();
        self.automatic = self
            .automatic
            .filter(|&i| i != index)
            .map(|i| if i > index { i - 1 } else { i });
        self.top = self.top.min(self.users.len().saturating_sub(rows));
        self.edit_draft();
    }

    pub fn edit_draft(&mut self) {
        self.selected = None;
        self.revealed.fill(false);
        self.error = None;
        self.field = 0;
    }

    pub fn choose_automatic(&mut self) {
        self.revealed.fill(false);
        self.choosing_automatic = !self.choosing_automatic;
    }

    pub fn toggle_automatic(&mut self) {
        self.revealed.fill(false);
        self.choosing_automatic = false;
        self.automatic = if self.automatic.is_none() && !self.users.is_empty() {
            Some(self.selected.unwrap_or(0))
        } else {
            None
        };
    }

    pub fn scroll(&mut self, forward: bool, rows: usize) {
        self.top = self.top.min(self.users.len().saturating_sub(rows));
        if forward && self.top + rows < self.users.len() {
            self.top += 1;
        } else if !forward {
            self.top = self.top.saturating_sub(1);
        }
    }

    pub fn approve(&mut self) {
        if self.users.is_empty() {
            self.error = Some("Add at least one account before reviewing this installation");
        } else if self.name.len != 0 || self.password.len != 0 || self.confirm.len != 0 {
            self.error = Some("Add the account in this form before continuing");
        } else {
            self.approved = true;
        }
    }
}
