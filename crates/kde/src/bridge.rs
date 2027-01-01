//! `Hansei`, the connection to the daemon as QML sees it. Calls and answers are JSON.
//!
//! ```text
//! Hansei.call(7, "decide", '{"id":…}')  ──▶  answered(7, '{"written":true}') or refused(7, "…")
//! ```

// cxx-qt generates the FFI; there is no unsafe code written by hand.
#![allow(unsafe_code)]

use std::pin::Pin;

use cxx_qt::{CxxQtType, Initialize, Threading};
use cxx_qt_lib::{QString, QStringList};
use serde_json::Value;

use crate::link::{self, Link, News, Places, Setup};
use qobject::Trouble;

#[cxx_qt::bridge]
mod qobject {
    unsafe extern "C++" {
        include!("cxx-qt-lib/qstring.h");
        type QString = cxx_qt_lib::QString;
        include!("cxx-qt-lib/qstringlist.h");
        type QStringList = cxx_qt_lib::QStringList;
    }

    /// Why there is no connection.
    #[qenum(Hansei)]
    enum Trouble {
        None,
        Setup,
        NoAnswer,
        NoProgram,
        NoStart,
    }

    // News comes from the thread of the link.
    impl cxx_qt::Threading for Hansei {}
    impl cxx_qt::Initialize for Hansei {}

    extern "RustQt" {
        #[qobject]
        #[qml_element]
        #[qml_singleton]
        #[qproperty(bool, connected, READ, NOTIFY)]
        /// Notifies each time it is found, also when it is the same as before.
        #[qproperty(Trouble, trouble, READ, NOTIFY)]
        /// What the trouble is about: a program or a message.
        #[qproperty(QString, about, READ, NOTIFY = trouble_changed)]
        #[qproperty(bool, demo_build, cxx_name = "demoBuild", READ, CONSTANT)]
        type Hansei = super::HanseiRust;

        /// Connects again after trouble.
        #[qinvokable]
        fn start(self: &Hansei);

        /// Calls a method with parameters as JSON.
        #[qinvokable]
        fn call(self: &Hansei, id: i32, method: &QString, params: &QString);

        /// Writes the first settings, then connects.
        #[qinvokable]
        fn setup(self: &Hansei, vault: &QString, allow: &QStringList, block: &QStringList);

        #[qsignal]
        fn answered(self: Pin<&mut Hansei>, id: i32, result: QString);
        #[qsignal]
        fn refused(self: Pin<&mut Hansei>, id: i32, error: QString);
        /// The connection ended before the answer came.
        #[qsignal]
        fn dropped(self: Pin<&mut Hansei>, id: i32);
        #[qsignal]
        fn happened(
            self: Pin<&mut Hansei>,
            kind: QString,
            batch: QString,
            text: QString,
            path: QString,
        );
    }
}

/// Backing data of `Hansei`.
pub struct HanseiRust {
    connected: bool,
    trouble: Trouble,
    about: QString,
    demo_build: bool,
    /// None until Qt has made the object.
    link: Option<Link>,
}

impl Default for HanseiRust {
    fn default() -> Self {
        Self {
            connected: false,
            trouble: Trouble::None,
            about: QString::default(),
            demo_build: cfg!(feature = "demo"),
            link: None,
        }
    }
}

impl Initialize for qobject::Hansei {
    fn initialize(mut self: Pin<&mut Self>) {
        let qt = self.qt_thread();
        let link = Link::new(Places::of_this_user(), move |news| {
            let _ = qt.queue(move |hansei| hansei.take(news)); // fails when the app ends
        });
        link.start();
        self.as_mut().rust_mut().link = Some(link);
    }
}

impl qobject::Hansei {
    fn start(&self) {
        if let Some(link) = &self.link {
            link.start();
        }
    }

    fn call(&self, id: i32, method: &QString, params: &QString) {
        if let (Some(link), Ok(id)) = (&self.link, id.try_into()) {
            link.call(id, &method.to_string(), &params.to_string());
        }
    }

    fn setup(&self, vault: &QString, allow: &QStringList, block: &QStringList) {
        let Some(link) = &self.link else {
            return;
        };
        link.setup(Setup {
            vault: vault.to_string(),
            allow: allow.iter().map(ToString::to_string).collect(),
            block: block.iter().map(ToString::to_string).collect(),
        });
    }

    /// On the Qt thread.
    fn take(mut self: Pin<&mut Self>, news: News) {
        match news {
            News::Connected => self.set_link_state(true),
            News::Disconnected => self.set_link_state(false),
            News::Trouble(trouble, about) => {
                let mut data = self.as_mut().rust_mut();
                data.trouble = trouble.into();
                data.about = QString::from(&about);
                self.trouble_changed();
            }
            News::Answer(id, Ok(result)) => self.answered(number(id), QString::from(&result)),
            News::Answer(id, Err(error)) => self.refused(number(id), QString::from(&error)),
            News::Dropped(id) => self.dropped(number(id)),
            News::Event(event) => {
                let text = |name: &str| {
                    let value = event.get(name).and_then(Value::as_str);
                    QString::from(value.unwrap_or_default())
                };
                self.happened(text("kind"), text("batch"), text("text"), text("path"));
            }
        }
    }

    fn set_link_state(mut self: Pin<&mut Self>, connected: bool) {
        self.as_mut().rust_mut().connected = connected;
        self.connected_changed();
    }
}

/// The ID came from QML, so it fits.
fn number(id: u64) -> i32 {
    id.try_into().unwrap_or_default()
}

impl From<link::Trouble> for Trouble {
    fn from(trouble: link::Trouble) -> Self {
        match trouble {
            link::Trouble::None => Self::None,
            link::Trouble::Setup => Self::Setup,
            link::Trouble::NoAnswer => Self::NoAnswer,
            link::Trouble::NoProgram => Self::NoProgram,
            link::Trouble::NoStart => Self::NoStart,
        }
    }
}
