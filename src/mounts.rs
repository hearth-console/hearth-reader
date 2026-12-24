//! The drives of a Linux system, from what the kernel tells of its mounts.

use std::ffi::OsString;
use std::fs::{self, File};
use std::io;
use std::os::unix::ffi::OsStringExt;
use std::path::{Path, PathBuf};

use rustix::event::{PollFd, PollFlags, poll};

use crate::hearth;

/// What the kernel tells of the mounts of this process.
const MOUNTS: &str = "/proc/self/mountinfo";
/// Where the drives are: in Hearth, or where udisks2 mounts them on the other
/// systems.
const UNDER: [&str; 3] = [hearth::DRIVES, "/run/media", "/media"];

/// The mounts of the drives, as they were last read.
pub struct Mounts {
    /// Tells when any mount changes.
    watched: File,
    /// A line of [`MOUNTS`] for each, in the encoding of its label.
    drives: Vec<Vec<u8>>,
}

impl Mounts {
    pub fn open() -> io::Result<Self> {
        Ok(Self {
            watched: File::open(MOUNTS)?,
            drives: of_drives(&fs::read(MOUNTS)?),
        })
    }

    /// Where they are.
    pub fn drives(&self) -> Vec<PathBuf> {
        let drives = self.drives.iter();
        drives.filter_map(|line| mount_point(line)).collect()
    }

    pub fn have_changed(&self) -> io::Result<bool> {
        Ok(of_drives(&fs::read(MOUNTS)?) != self.drives)
    }

    /// Waits until a drive comes or goes.
    pub fn wait(&mut self) -> io::Result<()> {
        while !self.have_changed()? {
            let mut watched = [PollFd::new(&self.watched, PollFlags::PRI)];
            poll(&mut watched, None)?;
        }
        self.drives = of_drives(&fs::read(MOUNTS)?);
        Ok(())
    }
}

fn of_drives(mounts: &[u8]) -> Vec<Vec<u8>> {
    let lines = mounts.split(|byte| *byte == b'\n');
    lines
        .filter(|line| mount_point(line).is_some_and(|at| is_drive(&at)))
        .map(<[u8]>::to_vec)
        .collect()
}

fn is_drive(at: &Path) -> bool {
    UNDER
        .iter()
        // The directory of the drives can be a mount too.
        .any(|under| at.starts_with(under) && at != Path::new(under))
}

/// Where the mount of a line is: its fifth field, where the spaces and a few
/// others are written as their number in base eight.
fn mount_point(line: &[u8]) -> Option<PathBuf> {
    let field = line.split(|byte| *byte == b' ').nth(4)?;
    let mut path = Vec::with_capacity(field.len());
    let mut rest = field;
    while let Some((&byte, after)) = rest.split_first() {
        let number = after.get(..3).filter(|_| byte == b'\\');
        let number = number.and_then(|it| u8::from_str_radix(str::from_utf8(it).ok()?, 8).ok());
        path.push(number.unwrap_or(byte));
        rest = if number.is_some() { &after[3..] } else { after };
    }
    Some(OsString::from_vec(path).into())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_the_drives_are_followed() -> io::Result<()> {
        let mounts = b"22 29 0:21 / /proc rw,relatime - proc proc rw\n\
            90 29 8:17 / /run/media/me/My\\040comics ro,nosuid - exfat /dev/sdb1 ro\n\
            93 29 0:27 /media /run/hearth/drives ro - tmpfs tmpfs rw\n\
            94 93 8:65 / /run/hearth/drives/me/TV ro - exfat /dev/sde1 ro\n\
            91 29 8:33 / /media/me/CAF\xc9 ro - vfat /dev/sdc1 ro\n\
            92 29 8:49 / /mediatheque rw - ext4 /dev/sdd1 rw\n";
        let drives = Mounts {
            watched: File::open("/dev/null")?,
            drives: of_drives(mounts),
        }
        .drives();
        let latin = OsString::from_vec(b"/media/me/CAF\xc9".to_vec());
        assert_eq!(
            drives,
            [
                PathBuf::from("/run/media/me/My comics"),
                PathBuf::from("/run/hearth/drives/me/TV"),
                latin.into()
            ]
        );
        Ok(())
    }
}
