//! Read only the fixed release paths from a trusted ext2 image. No mount,
//! extraction, links, recursive traversal or execution of guest binaries.
use std::{
    env,
    fs::{self, File},
    io::{self, Error, Read, Result, Seek, SeekFrom},
    path::{Path, PathBuf},
};

fn u16_at(b: &[u8], i: usize) -> u16 {
    u16::from_le_bytes(b[i..i + 2].try_into().unwrap())
}
fn u32_at(b: &[u8], i: usize) -> u64 {
    u32::from_le_bytes(b[i..i + 4].try_into().unwrap()).into()
}

struct Ext2 {
    file: File,
    len: u64,
    block: u64,
    inodes: u64,
    per_group: u64,
    inode_size: u64,
}
impl Ext2 {
    fn open(path: &Path) -> Result<Self> {
        let mut file = regular(path)?;
        let len = file.metadata()?.len();
        let mut s = [0; 256];
        file.seek(SeekFrom::Start(1024))?;
        file.read_exact(&mut s)?;
        // The release packer uses classic ext2 with 32-byte group descriptors.
        // Allow the file-type directory feature, reject journals and extents.
        let log = u32_at(&s, 24);
        let inodes = u32_at(&s, 0);
        let per_group = u32_at(&s, 40);
        let inode_size = u64::from(u16_at(&s, 88));
        if log > 2
            || u16_at(&s, 56) != 0xef53
            || u16_at(&s, 58) != 1
            || u32_at(&s, 92) & 4 != 0
            || u32_at(&s, 96) & !2 != 0
            || inodes < 2
            || per_group == 0
            || !matches!(inode_size, 128 | 256)
            || len != u32_at(&s, 4) * (1024 << log)
            || len > 2_000_000_000
        {
            return Err(Error::other(
                "expected a clean, complete ext2 image of at most 2 GB",
            ));
        }
        Ok(Self {
            file,
            len,
            block: 1024 << log,
            inodes,
            per_group,
            inode_size,
        })
    }

    fn read(&mut self, offset: u64, bytes: &mut [u8]) -> Result<()> {
        if offset == 0 || offset + bytes.len() as u64 > self.len {
            return Err(Error::other("invalid ext2 offset"));
        }
        self.file.seek(SeekFrom::Start(offset))?;
        self.file.read_exact(bytes)
    }

    fn inode(&mut self, id: u64, kind: u16) -> Result<[u8; 128]> {
        if id == 0 || id > self.inodes {
            return Err(Error::other("invalid ext2 inode"));
        }
        let group = (id - 1) / self.per_group;
        let index = (id - 1) % self.per_group;
        let mut table = [0; 4];
        self.read(self.block.max(2048) + group * 32 + 8, &mut table)?;
        let mut inode = [0; 128];
        self.read(
            u32_at(&table, 0) * self.block + index * self.inode_size,
            &mut inode,
        )?;
        if u16_at(&inode, 0) & 0xf000 != kind || u32_at(&inode, 32) & 0x80000 != 0 {
            return Err(Error::other("unexpected ext2 inode type or extent mapping"));
        }
        Ok(inode)
    }

    fn find(&mut self, dir: u64, name: &str) -> Result<u64> {
        let inode = self.inode(dir, 0x4000)?;
        let size = u32_at(&inode, 4);
        if size == 0 || !size.is_multiple_of(self.block) || size > 12 * self.block {
            return Err(Error::other("expected a small ext2 release directory"));
        }
        let mut bytes = vec![0; self.block as usize];
        for i in 0..(size / self.block) as usize {
            self.read(u32_at(&inode, 40 + 4 * i) * self.block, &mut bytes)?;
            let mut cursor = 0;
            while cursor + 8 <= bytes.len() {
                let id = u32_at(&bytes, cursor);
                let record = u16_at(&bytes, cursor + 4) as usize;
                let n = bytes[cursor + 6] as usize;
                if record < 8 + n || !record.is_multiple_of(4) || cursor + record > bytes.len() {
                    return Err(Error::other("invalid ext2 directory entry"));
                }
                if id != 0 && &bytes[cursor + 8..cursor + 8 + n] == name.as_bytes() {
                    return Ok(id);
                }
                cursor += record;
            }
        }
        Err(Error::other(format!("missing {name} in the guest image")))
    }

    fn marker(&mut self, dir: u64, name: &str, expected: &[u8]) -> Result<()> {
        let id = self.find(dir, name)?;
        let inode = self.inode(id, 0x8000)?;
        let mut bytes = vec![0; expected.len()];
        self.read(u32_at(&inode, 40) * self.block, &mut bytes)?;
        if bytes != expected
            || u32_at(&inode, 4) != expected.len() as u64
            || u32_at(&inode, 108) != 0
        {
            return Err(Error::other(format!("wrong compiler image marker {name}")));
        }
        Ok(())
    }

    fn check(&mut self) -> Result<()> {
        let work = self.find(2, "work")?;
        self.marker(
            work,
            ".ditto-prepared",
            build_guest::prepared_marker("i686-unknown-linux-gnu").as_bytes(),
        )?;
        let project = self.find(work, "dittoKEYS")?;
        self.marker(project, ".ditto-edit", b"6")?;
        for name in ["input", "output"] {
            let id = self.find(2, name)?;
            self.inode(id, 0x4000)?;
        }
        Ok(())
    }
}

fn check_path(path: &Path, directory: bool) -> Result<()> {
    let m = fs::symlink_metadata(path)?;
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        if m.file_attributes() & 0x400 != 0 {
            return Err(Error::other("unexpected reparse point in disk path"));
        }
    }
    if (directory && !m.is_dir()) || (!directory && !m.is_file()) {
        return Err(Error::other("unexpected file type in disk path"));
    }
    Ok(())
}
fn regular(path: &Path) -> Result<File> {
    check_path(path, false)?;
    File::open(path)
}

fn install(mut disk: Ext2, dest: &Path) -> Result<()> {
    disk.file.rewind()?;
    if dest.try_exists()? {
        // IndexedDB overlays are keyed by this name, never replace a version.
        let mut previous = regular(dest)?;
        let mut lhs = [0; 32768];
        let mut rhs = [0; 32768];
        if previous.metadata()?.len() == disk.len {
            let mut left = disk.len;
            while left != 0 {
                let n = left.min(lhs.len() as u64) as usize;
                disk.file.read_exact(&mut lhs[..n])?;
                previous.read_exact(&mut rhs[..n])?;
                if lhs[..n] != rhs[..n] {
                    break;
                }
                left -= n as u64;
            }
            if left == 0 {
                return Ok(());
            }
        }
        return Err(Error::other(
            "disk ID already used, choose a new DITTOKEYS_WEB_IMAGE",
        ));
    }
    let mut output = File::create_new(dest)?;
    if io::copy(&mut disk.file.take(disk.len + 1), &mut output)? != disk.len {
        return Err(Error::other("compiler image size changed during packaging"));
    }
    output.sync_all()?;
    Ok(())
}

fn valid_id(id: &str) -> bool {
    !id.is_empty()
        && id
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'-'))
}

pub fn prepare(dir: &Path) -> Result<()> {
    let source = env::var_os("DITTOKEYS_WEB_DISK").map(PathBuf::from);
    let Some(id) = env::var_os("DITTOKEYS_WEB_IMAGE") else {
        if source.is_some() {
            return Err(Error::other(
                "DITTOKEYS_WEB_DISK requires DITTOKEYS_WEB_IMAGE",
            ));
        }
        return Ok(());
    };
    let name = id
        .to_str()
        .filter(|s| valid_id(s))
        .ok_or_else(|| Error::other("invalid DITTOKEYS_WEB_IMAGE"))?;
    check_path(
        dir.parent()
            .ok_or_else(|| Error::other("missing target directory"))?,
        true,
    )?;
    check_path(dir, true)?;
    let dest = dir.join(format!("{name}.ext2"));
    let mut disk = Ext2::open(source.as_deref().unwrap_or(&dest))?;
    disk.check()?;
    if source.is_some() {
        install(disk, &dest)?;
    }
    println!("Checked browser compiler disk {}", dest.display());
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn compiler_disk_requires_the_matching_browser_protocol() -> Result<()> {
        // Model the direct blocks read by the packager. This fixture has
        // no boot code, block allocation tables or executable payloads.
        use std::io::Write;
        const B: usize = 1024;
        let mut data = vec![0u8; 12 * B];
        let put = |buf: &mut [u8], at: usize, n: u32| {
            buf[at..at + 4].copy_from_slice(&n.to_le_bytes());
        };
        for (offset, n) in [(0, 8), (4, 12), (40, 8), (56, 0x1ef53), (88, 128)] {
            put(&mut data, B + offset, n);
        }
        put(&mut data, 2 * B + 8, 3);
        for (id, entries) in [
            (2, &[(3, "work"), (4, "input"), (5, "output")][..]),
            (3, &[(6, ".ditto-prepared"), (7, "dittoKEYS")]),
            (4, &[]),
            (5, &[]),
            (7, &[(8, ".ditto-edit")]),
        ] {
            let ino = 3 * B + 128 * (id - 1);
            put(&mut data, ino, 0x4000);
            put(&mut data, ino + 4, B as u32);
            put(&mut data, ino + 40, (id + 3) as u32);
            for (i, &(target, name)) in entries.iter().enumerate() {
                let at = (id + 3) * B + i * 32;
                let len = if i + 1 == entries.len() {
                    B - i * 32
                } else {
                    32
                };
                put(&mut data, at, target);
                put(&mut data, at + 4, (name.len() as u32) << 16 | len as u32);
                data[at + 8..at + 8 + name.len()].copy_from_slice(name.as_bytes());
            }
        }
        let path = env::temp_dir().join(format!("ditto-guest-marker-{}.ext2", std::process::id()));
        let mut out = File::create_new(&path)?;
        let current = build_guest::prepared_marker("i686-unknown-linux-gnu");
        for marker in [
            "i686-unknown-linux-gnu",
            "x86_64-unknown-linux-gnu",
            current,
        ] {
            for (id, text) in [(6, marker), (8, "6")] {
                let ino = 3 * B + 128 * (id - 1);
                put(&mut data, ino, 0x8000);
                put(&mut data, ino + 4, text.len() as u32);
                put(&mut data, ino + 40, (id + 3) as u32);
                let at = (id + 3) * B;
                data[at..at + text.len()].copy_from_slice(text.as_bytes());
            }
            out.rewind()?;
            out.write_all(&data)?;
            out.flush()?;
            let result = Ext2::open(&path)?.check();
            if marker == current {
                result?;
            } else {
                assert!(result.unwrap_err().to_string().contains(".ditto-prepared"));
            }
        }
        drop(out);
        fs::remove_file(path)
    }

    #[test]
    fn image_id_cannot_be_a_path() {
        assert!(valid_id("ditto_2026-2"));
        for id in ["", ".", "..", "c:/disk", r"..\disk", "a.ext2", "a?b", "a#b"] {
            assert!(!valid_id(id));
        }
    }

    #[test]
    #[ignore = "set DITTOKEYS_EXT2_FIXTURES to unpacked e2fsprogs test disks"]
    fn upstream_filesystems() -> Result<()> {
        let dir = PathBuf::from(env::var_os("DITTOKEYS_EXT2_FIXTURES").unwrap());
        let path = dir.join("r_min_itable.ext2");
        let mut disk = Ext2::open(&path)?;
        assert_eq!(disk.find(2, "lost+found")?, 11);
        assert_eq!(disk.find(2, "test")?, 12);
        assert!(
            disk.check()
                .unwrap_err()
                .to_string()
                .contains("missing work")
        );
        let temp = env::temp_dir().join(format!("ditto-disk-{}.ext2", std::process::id()));
        assert!(!temp.try_exists()?);
        install(disk, &temp)?;
        assert_eq!(fs::read(&temp)?, fs::read(&path)?);
        install(Ext2::open(&path)?, &temp)?;
        let other = Ext2::open(&dir.join("d_rdump_safe.ext2"))?;
        assert!(install(other, &temp).is_err());
        assert_eq!(fs::read(&temp)?, fs::read(&path)?);
        fs::remove_file(temp)?;
        assert!(Ext2::open(&dir.join("f_bbinode.ext2")).is_err());
        Ok(())
    }

    #[test]
    #[ignore = "set DITTOKEYS_WEB_DISK to the prepared CheerpX production disk"]
    fn prepared_image() -> Result<()> {
        Ext2::open(Path::new(&env::var_os("DITTOKEYS_WEB_DISK").unwrap()))?.check()
    }
}
