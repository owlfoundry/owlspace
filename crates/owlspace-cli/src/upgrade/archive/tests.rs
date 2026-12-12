use super::*;

const WRAPPER: &str = "owlspace-1.2.3-target";
const IMAGE: &[u8] = b"candidate image";

#[derive(Clone, Copy)]
enum Kind {
    Regular,
    Directory,
    Link,
    #[cfg(unix)]
    HardLink,
}

#[cfg(unix)]
fn archive(entries: &[(&str, Kind, &[u8])]) -> File {
    let gzip =
        flate2::write::GzEncoder::new(tempfile::tempfile().unwrap(), flate2::Compression::fast());
    let mut archive = tar::Builder::new(gzip);
    for (name, kind, bytes) in entries {
        let mut header = tar::Header::new_ustar();
        header.set_entry_type(match kind {
            Kind::Regular => tar::EntryType::Regular,
            Kind::Directory => tar::EntryType::Directory,
            Kind::Link => tar::EntryType::Symlink,
            Kind::HardLink => tar::EntryType::Link,
        });
        header.set_mode(0o755);
        header.set_size(bytes.len() as u64);
        // Construct invalid path fixtures without tar's write-time path normalization.
        let path = header.as_ustar_mut().unwrap();
        path.name[..name.len()].copy_from_slice(name.as_bytes());
        header.set_cksum();
        archive.append(&header, *bytes).unwrap();
    }
    archive.into_inner().unwrap().finish().unwrap()
}

#[cfg(windows)]
fn archive(entries: &[(&str, Kind, &[u8])]) -> File {
    use std::io::Write as _;
    use zip::{CompressionMethod, ZipWriter, write::SimpleFileOptions};
    let mut archive = ZipWriter::new(tempfile::tempfile().unwrap());
    for (name, kind, bytes) in entries {
        let options = SimpleFileOptions::default().compression_method(CompressionMethod::Deflated);
        match kind {
            Kind::Regular => {
                archive.start_file(*name, options).unwrap();
                archive.write_all(bytes).unwrap();
            }
            Kind::Directory => archive.add_directory(*name, options).unwrap(),
            Kind::Link => archive.add_symlink(*name, "unrelated", options).unwrap(),
        }
    }
    archive.finish().unwrap()
}

#[test]
fn extracts_only_the_binary_from_the_release_layout() {
    let scratch = tempfile::tempdir().unwrap();
    let stage = scratch.path().join(EXECUTABLE);
    let path = format!("{WRAPPER}/{EXECUTABLE}");
    let license = format!("{WRAPPER}/LICENSE");
    let entries = [
        (WRAPPER, Kind::Directory, b"" as &[u8]),
        (&license, Kind::Regular, b"BSD license"),
        (&path, Kind::Regular, IMAGE),
    ];
    extract(archive(&entries), WRAPPER, &stage).unwrap();
    assert_eq!(std::fs::read(&stage).unwrap(), IMAGE);
    assert_eq!(std::fs::read_dir(scratch.path()).unwrap().count(), 1);
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt as _;
        assert_eq!(
            stage.metadata().unwrap().permissions().mode() & 0o777,
            0o755
        );
    }
    assert!(extract(archive(&entries), WRAPPER, &stage).is_err());
    assert_eq!(std::fs::read(stage).unwrap(), IMAGE);
}

#[test]
fn rejects_links_traversal_and_extra_files() {
    let scratch = tempfile::tempdir().unwrap();
    let entries = [
        ("../escape", Kind::Regular, IMAGE),
        ("/absolute", Kind::Regular, IMAGE),
        ("..\\escape", Kind::Regular, IMAGE),
        ("other-executable", Kind::Regular, IMAGE),
        ("extra-directory", Kind::Directory, b""),
        #[cfg(unix)]
        (EXECUTABLE, Kind::HardLink, b""),
    ];
    for (index, entry) in entries.into_iter().enumerate() {
        let stage = scratch.path().join(format!("candidate-{index}"));
        let items = if entry.0 == EXECUTABLE {
            vec![entry]
        } else {
            vec![(EXECUTABLE, Kind::Regular, IMAGE), entry]
        };
        assert!(matches!(
            extract(archive(&items), WRAPPER, &stage),
            Err(Error::Archive)
        ));
    }
    assert!(matches!(
        extract(
            archive(&[(EXECUTABLE, Kind::Link, b"")]),
            WRAPPER,
            &scratch.path().join("link")
        ),
        Err(Error::Archive)
    ));
}

#[test]
fn rejects_duplicate_and_oversized_executables() {
    let scratch = tempfile::tempdir().unwrap();
    let good = (EXECUTABLE, Kind::Regular, IMAGE);
    #[cfg(unix)]
    let duplicated = archive(&[good, good]);
    #[cfg(windows)]
    let duplicated = {
        // ZipWriter prevents duplicate names; mutate equal-length raw local and central names.
        use std::io::Write as _;
        let other = "dup-name.exe";
        assert_eq!(other.len(), EXECUTABLE.len());
        let mut bytes = Vec::new();
        let mut original = archive(&[good, (other, Kind::Regular, IMAGE)]);
        original.rewind().unwrap();
        original.read_to_end(&mut bytes).unwrap();
        let matches: Vec<_> = bytes
            .windows(other.len())
            .enumerate()
            .filter_map(|(i, name)| (name == other.as_bytes()).then_some(i))
            .collect();
        assert_eq!(matches.len(), 2);
        for i in matches {
            bytes[i..i + other.len()].copy_from_slice(EXECUTABLE.as_bytes());
        }
        let mut file = tempfile::tempfile().unwrap();
        file.write_all(&bytes).unwrap();
        file
    };
    assert!(matches!(
        extract(duplicated, WRAPPER, &scratch.path().join("duplicate")),
        Err(Error::Archive)
    ));
    let mut output = tempfile::tempfile().unwrap();
    let mut layout = Layout {
        wrapper: WRAPPER,
        binary: false,
        directory: false,
        license: false,
        flat: false,
    };
    assert!(matches!(
        layout.binary(EXEC_LIMIT + 1, &mut io::empty(), &mut output),
        Err(Error::TooLarge)
    ));
    assert_eq!(output.metadata().unwrap().len(), 0);
}
