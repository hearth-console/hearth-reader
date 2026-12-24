//! The window (`cpp/window.h`), and the pictures that it asks for.

use std::io;
use std::path::PathBuf;
use std::sync::Arc;

use cxx::UniquePtr;
use cxx_qt::Threading;
use hearth_controller::Heard;

use crate::bridge::reader::{self, ffi::Reader};
use crate::gallery::{self, Gallery};
use crate::table::Table;

#[cxx::bridge(namespace = "hearth::reader")]
mod ffi {
    // SAFETY: declared with the header that defines them; `installTranslation`
    // and `installTypeface` give the application a translator and a typeface,
    // whose data lasts as long as the program.
    unsafe extern "C++" {
        include!("hearth-reader/window.h");
        type Reader = crate::bridge::reader::ffi::Reader;
        type Window;

        /// The reader must outlive the window.
        #[rust_name = "new_window"]
        unsafe fn newWindow(reader: Pin<&mut Reader>, pictures: Box<Pictures>)
        -> UniquePtr<Window>;
        /// Whether the view is loaded, and shown.
        fn open(self: Pin<&mut Window>) -> bool;
        /// Those that the system prefers, the first the best, as BCP 47 writes
        /// them.
        fn languages() -> Vec<String>;

        #[rust_name = "give_memory_back"]
        fn giveMemoryBack();
        #[rust_name = "install_translation"]
        fn installTranslation(translation: &'static [u8]);
        #[rust_name = "install_typeface"]
        fn installTypeface(typeface: &'static [u8]);

        type Reply;
        /// Whether the view still waits for the picture.
        fn wanted(self: &Reply) -> bool;
        /// Gives the pixels, four bytes for each; none when it is missing.
        fn finish(self: Pin<&mut Reply>, width: u32, height: u32, pixels: &[u8]);
    }

    extern "Rust" {
        type Pictures;
        /// Reads a picture on another thread. Called from any thread.
        fn read(self: &Pictures, address: &str, reply: UniquePtr<Reply>);
    }
}

pub use ffi::{give_memory_back, install_translation, install_typeface, languages};

// SAFETY: it only holds a QPromise, which any one thread may fulfil.
unsafe impl Send for ffi::Reply {}

struct Waiting(UniquePtr<ffi::Reply>);

impl gallery::Reply for Waiting {
    fn is_wanted(&self) -> bool {
        self.0.as_ref().is_some_and(ffi::Reply::wanted)
    }

    fn finish(mut self: Box<Self>, width: u32, height: u32, pixels: &[u8]) {
        if let Some(reply) = self.0.as_mut() {
            reply.finish(width, height, pixels);
        }
    }
}

struct Pictures(Arc<Gallery>);

impl Pictures {
    fn read(&self, address: &str, reply: UniquePtr<ffi::Reply>) {
        // A reply that is dropped is one without a picture.
        if let Ok(asked) = address.parse() {
            self.0.show(asked, Box::new(Waiting(reply)));
        }
    }
}

#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error("the view cannot be loaded")]
    View,
    #[error("cannot start a thread: {0}")]
    Thread(#[from] io::Error),
}

/// The window over the whole screen, and what it shows, which outlives it: the
/// fields are dropped in order.
pub struct Window {
    _window: UniquePtr<ffi::Window>,
    reader: UniquePtr<Reader>,
}

impl Window {
    /// Only shows the comics of these directories beside those of the server, or
    /// without any, those of the drives.
    pub fn open(table: Table, directories: Vec<PathBuf>) -> Result<Self, Error> {
        let mut reader = reader::new(table);
        let gallery = reader.as_mut().ok_or(Error::View)?.start(directories)?;
        // SAFETY: `Self` drops the reader after the window; on an error, the
        // window, declared last, is dropped first.
        let mut window = unsafe {
            ffi::new_window(
                reader.as_mut().ok_or(Error::View)?,
                Box::new(Pictures(gallery)),
            )
        };
        if !window.as_mut().is_some_and(|window| window.open()) {
            return Err(Error::View);
        }
        Ok(Self {
            _window: window,
            reader,
        })
    }

    /// Takes what is heard from the controllers, from any thread; false once
    /// the window has closed.
    pub fn listener(&self) -> Option<Box<dyn Fn(Heard) -> bool + Send + Sync>> {
        let reader = self.reader.as_ref()?.qt_thread();
        Some(Box::new(move |heard| {
            reader.queue(move |reader| reader.hear(heard)).is_ok()
        }))
    }
}
