//! A key that an earlier Hansei stored, in a keyring that is locked: it has to be unlocked
//! before the key is read. The keyring here is a small one on a bus of its own.

use std::collections::HashMap;
use std::io::{BufRead, BufReader};
use std::process::{Child, Command, Stdio};
use std::sync::{Arc, Mutex};

use zbus::blocking::connection::Builder;
use zbus::zvariant::{ObjectPath, OwnedObjectPath, OwnedValue, Value};
use zbus::{fdo, interface};

const SERVICE: &str = "/org/freedesktop/secrets";
const COLLECTION: &str = "/org/freedesktop/secrets/collection/login";
const ITEM: &str = "/org/freedesktop/secrets/collection/login/1";
const SESSION: &str = "/org/freedesktop/secrets/session/1";
/// The child process that asks for the key, on the bus of the test.
const ASKING: &str = "HANSEI_TEST_ASKING";
const KEY_BYTES: usize = 128;

type Calls = Arc<Mutex<Vec<&'static str>>>;

fn path(text: &'static str) -> OwnedObjectPath {
    ObjectPath::from_static_str_unchecked(text).into()
}

struct Service(Calls);

#[interface(name = "org.freedesktop.Secret.Service")]
impl Service {
    fn open_session(&self, _algorithm: &str, _input: Value<'_>) -> (OwnedValue, OwnedObjectPath) {
        let public = Value::from(vec![2_u8; KEY_BYTES]);
        (public.try_into().unwrap(), path(SESSION))
    }

    fn read_alias(&self, _name: &str) -> OwnedObjectPath {
        path(COLLECTION)
    }

    /// An entry without the attribute `target` is not found this way.
    fn search_items(
        &self,
        _attributes: HashMap<String, String>,
    ) -> (Vec<OwnedObjectPath>, Vec<OwnedObjectPath>) {
        (Vec::new(), Vec::new())
    }

    fn unlock(&self, objects: Vec<OwnedObjectPath>) -> (Vec<OwnedObjectPath>, OwnedObjectPath) {
        self.0.lock().unwrap().push("unlock");
        (objects, path("/"))
    }
}

struct Collection(Calls);

#[interface(name = "org.freedesktop.Secret.Collection")]
impl Collection {
    fn search_items(&self, _attributes: HashMap<String, String>) -> Vec<OwnedObjectPath> {
        vec![path(ITEM)]
    }

    #[zbus(property)]
    fn locked(&self) -> bool {
        !self.0.lock().unwrap().contains(&"unlock")
    }
}

struct Item(Calls);

#[interface(name = "org.freedesktop.Secret.Item")]
impl Item {
    /// The test only asks for the order of the calls, so there is no secret to encrypt.
    fn get_secret(&self, _session: OwnedObjectPath) -> fdo::Result<()> {
        self.0.lock().unwrap().push("read");
        Err(fdo::Error::Failed("no secret".into()))
    }
}

/// A D-Bus daemon that ends with this value.
struct Bus {
    daemon: Child,
    address: String,
}

impl Bus {
    fn start() -> Self {
        let mut daemon = Command::new("dbus-daemon")
            .args(["--session", "--nofork", "--print-address"])
            .stdout(Stdio::piped())
            .spawn()
            .expect("dbus-daemon");
        let mut address = String::new();
        BufReader::new(daemon.stdout.take().unwrap())
            .read_line(&mut address)
            .unwrap();
        Self {
            daemon,
            address: address.trim().to_owned(),
        }
    }
}

impl Drop for Bus {
    fn drop(&mut self) {
        let _ = self.daemon.kill();
        let _ = self.daemon.wait();
    }
}

#[test]
fn a_locked_keyring_is_unlocked_first() {
    if std::env::var_os(ASKING).is_some() {
        let _ = hansei_secrets::get("claude");
        return;
    }

    let bus = Bus::start();
    let calls = Calls::default();
    let _keyring = Builder::address(bus.address.as_str())
        .unwrap()
        .name("org.freedesktop.secrets")
        .unwrap()
        .serve_at(SERVICE, Service(Arc::clone(&calls)))
        .unwrap()
        .serve_at(COLLECTION, Collection(Arc::clone(&calls)))
        .unwrap()
        .serve_at(ITEM, Item(Arc::clone(&calls)))
        .unwrap()
        .build()
        .unwrap();

    let asking = Command::new(std::env::current_exe().unwrap())
        .args(["--exact", "a_locked_keyring_is_unlocked_first"])
        .env(ASKING, "1")
        .env("DBUS_SESSION_BUS_ADDRESS", &bus.address)
        .output()
        .unwrap();
    assert!(asking.status.success());
    assert_eq!(*calls.lock().unwrap(), ["unlock", "read"]);
}
