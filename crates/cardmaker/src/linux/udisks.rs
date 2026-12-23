//! What is asked of udisks2 over the system bus.

use crate::Problem;
use std::{collections::HashMap, path::Path};
use zbus::{
    Message,
    blocking::Connection,
    zvariant::{DynamicType, OwnedObjectPath, OwnedValue, Value},
};

const UDISKS: &str = "org.freedesktop.UDisks2";

pub(super) struct Udisks {
    bus: Connection,
}

pub(super) fn no_options() -> HashMap<&'static str, Value<'static>> {
    HashMap::new()
}

impl Udisks {
    pub fn new() -> Result<Self, Problem> {
        let bus = Connection::system().map_err(|_| Problem::PartMissing("udisks2".into()))?;
        Ok(Self { bus })
    }

    pub fn object(&self, device: &Path) -> Result<OwnedObjectPath, Problem> {
        let name = device.file_name().unwrap_or_default().to_string_lossy();
        let path = format!("/org/freedesktop/UDisks2/block_devices/{name}");
        OwnedObjectPath::try_from(path).map_err(|e| Problem::WriteFailed(e.to_string()))
    }

    pub fn call<B>(&self, object: &OwnedObjectPath, interface: &str, method: &str, body: &B) -> Result<Message, Problem>
    where
        B: serde::Serialize + DynamicType,
    {
        let interface = format!("{UDISKS}.{interface}");
        self.bus.call_method(Some(UDISKS), object, Some(interface.as_str()), method, body).map_err(problem)
    }

    /// The drive a disk is in, which is what can be ejected.
    pub fn drive(&self, disk: &OwnedObjectPath) -> Option<OwnedObjectPath> {
        let question = ("org.freedesktop.UDisks2.Block", "Drive");
        let answer =
            self.bus.call_method(Some(UDISKS), disk, Some("org.freedesktop.DBus.Properties"), "Get", &question);
        OwnedObjectPath::try_from(answer.ok()?.body().deserialize::<OwnedValue>().ok()?).ok()
    }
}

fn problem(error: zbus::Error) -> Problem {
    let zbus::Error::MethodError(name, text, _) = &error else { return Problem::WriteFailed(error.to_string()) };
    let text = text.as_deref().unwrap_or_default();
    let is = |part: &str| name.contains(part);
    if is("NotAuthorized") {
        Problem::NotAllowed
    } else if is("DeviceBusy") || text.contains("resource busy") {
        Problem::InUse
    } else if is("ServiceUnknown") || is("Spawn") {
        Problem::PartMissing("udisks2".into())
    } else if is("UnknownObject") || is("UnknownMethod") || text.contains("No medium") || text.contains("No such") {
        Problem::CardGone
    } else if text.contains("Read-only") {
        Problem::Locked
    } else {
        Problem::WriteFailed(text.into())
    }
}
