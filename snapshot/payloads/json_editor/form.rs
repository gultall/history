//! Typed document edit forms and UTF-8 field editing.
pub(super) use crate::path_field::Field;
use crate::{Buffer, Kind, Result, document};

fn selected_field(initial: &[u8]) -> Result<Field> {
    let mut field = Field::new(initial)?;
    field.select_all();
    Ok(field)
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Transition {
    New,
    Open,
    Exit,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Edit {
    Value(usize),
    Rename(usize),
    Add(usize),
    Insert(usize, usize),
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Focus {
    Name,
    Type,
    Value,
}

pub struct Value {
    pub kind: Kind,
    pub text: Field,
    pub boolean: bool,
    pub choose_type: bool,
}

impl Value {
    pub fn initial(kind: Kind, text: &[u8], choose_type: bool) -> Result<Self> {
        Ok(Self {
            kind,
            text: selected_field(text)?,
            boolean: text == b"true",
            choose_type,
        })
    }

    pub fn has_input(&self) -> bool {
        matches!(self.kind, Kind::String | Kind::Number | Kind::Boolean)
    }

    pub fn encode(&self) -> Result<Buffer<u8>> {
        let mut bytes = Buffer::new();
        let value: &[u8] = match self.kind {
            Kind::String => return document::quote(&self.text.bytes),
            Kind::Number => document::number(&self.text.bytes)?,
            Kind::Boolean if self.boolean => b"true",
            Kind::Boolean => b"false",
            Kind::Null => b"null",
            Kind::Object => b"{}",
            Kind::Array => b"[]",
        };
        bytes.append(value)?;
        Ok(bytes)
    }
}

pub struct Form {
    pub edit: Edit,
    pub name: Option<Field>,
    pub value: Option<Value>,
    pub focus: Focus,
}

impl Form {
    pub fn new(edit: Edit, name: Option<&[u8]>, value: Option<Value>) -> Result<Self> {
        let focus = if name.is_some() {
            Focus::Name
        } else if value.as_ref().is_some_and(|value| value.choose_type) {
            Focus::Type
        } else {
            Focus::Value
        };
        Ok(Self {
            edit,
            name: name.map(selected_field).transpose()?,
            value,
            focus,
        })
    }

    pub fn select_type(&mut self, kind: Kind) {
        if let Some(value) = self.value.as_mut() {
            value.kind = kind;
            self.focus = Focus::Type;
        }
    }

    pub fn select_boolean(&mut self, selected: bool) {
        if let Some(value) = self.value.as_mut() {
            value.boolean = selected;
            self.focus = Focus::Value;
        }
    }

    pub fn field(&self) -> Option<&Field> {
        match self.focus {
            Focus::Name => self.name.as_ref(),
            Focus::Value => self
                .value
                .as_ref()
                .filter(|v| matches!(v.kind, Kind::String | Kind::Number))
                .map(|v| &v.text),
            Focus::Type => None,
        }
    }

    pub fn field_mut(&mut self) -> Option<&mut Field> {
        match self.focus {
            Focus::Name => self.name.as_mut(),
            Focus::Value => self
                .value
                .as_mut()
                .filter(|v| matches!(v.kind, Kind::String | Kind::Number))
                .map(|v| &mut v.text),
            Focus::Type => None,
        }
    }

    pub fn key(&mut self, code: u64, shift: bool, ctrl: bool, locks: u64) -> Result<()> {
        if code == 15 {
            let order = [Focus::Name, Focus::Type, Focus::Value];
            let start = order.iter().position(|&focus| focus == self.focus).unwrap();
            for distance in 1..order.len() {
                let offset = if shift {
                    order.len() - distance
                } else {
                    distance
                };
                let candidate = order[(start + offset) % order.len()];
                let available = match candidate {
                    Focus::Name => self.name.is_some(),
                    Focus::Type => self.value.as_ref().is_some_and(|value| value.choose_type),
                    Focus::Value => self.value.as_ref().is_some_and(Value::has_input),
                };
                if available {
                    self.focus = candidate;
                    break;
                }
            }
            return Ok(());
        }
        match self.focus {
            Focus::Name => self.name.as_mut().unwrap().key(code, shift, ctrl, locks),
            Focus::Type if matches!(code, 105 | 106 | 103 | 108) => {
                let kind = self.value.as_ref().unwrap().kind;
                let current = Kind::ALL.iter().position(|&item| item == kind).unwrap();
                let offset = if matches!(code, 105 | 103) {
                    Kind::ALL.len() - 1
                } else {
                    1
                };
                self.select_type(Kind::ALL[(current + offset) % Kind::ALL.len()]);
                Ok(())
            }
            Focus::Type => Ok(()),
            Focus::Value => {
                let value = self.value.as_mut().unwrap();
                match value.kind {
                    Kind::String | Kind::Number => value.text.key(code, shift, ctrl, locks),
                    Kind::Boolean => {
                        match code {
                            20 | 105 | 103 => value.boolean = true,
                            33 | 106 | 108 => value.boolean = false,
                            57 => value.boolean = !value.boolean,
                            _ => {}
                        }
                        Ok(())
                    }
                    _ => Ok(()),
                }
            }
        }
    }
}
