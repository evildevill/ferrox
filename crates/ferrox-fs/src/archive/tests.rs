use std::io::Read;
use std::os::unix::fs::PermissionsExt;

use super::*;

struct Tmp(PathBuf);

impl Tmp {
    fn new(tag: &str) -> Tmp {
        static N: AtomicU64 = AtomicU64::new(0);
        let p = std::env::temp_dir().join(format!("ferrox-archive-{tag}-{}-{}", std::process::id(), N.fetch_add(1, Ordering::Relaxed)));
        let _ = fs::remove_dir_all(&p);
        fs::create_dir_all(&p).unwrap();
        Tmp(p)
    }
}

impl Drop for Tmp {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

struct Run {
    cancel: AtomicBool,
    done: AtomicU64,
    total: AtomicU64,
}

impl Run {
    fn new() -> Run {
        Run { cancel: AtomicBool::new(false), done: AtomicU64::new(0), total: AtomicU64::new(0) }
    }
    fn ctl(&self) -> Ctl<'_> {
        Ctl { cancel: &self.cancel, done: &self.done, total: &self.total }
    }
}

/// Bytes that compress somewhat, different for every seed.
fn data(len: usize, seed: u32) -> Vec<u8> {
    let mut x = seed.wrapping_mul(2_654_435_761).max(1);
    (0..len)
        .map(|i| {
            x ^= x << 13;
            x ^= x >> 17;
            x ^= x << 5;
            if i % 7 < 4 { b"ferrox "[i % 7] } else { (x % 251) as u8 }
        })
        .collect()
}

/// A small tree: nested folders, an empty file and folder, a big file (past the in-memory
/// limit), an executable, a non-ASCII name and a link.
fn tree(root: &Path) -> PathBuf {
    let top = root.join("Project");
    fs::create_dir_all(top.join("src/deep")).unwrap();
    fs::create_dir_all(top.join("empty")).unwrap();
    fs::write(top.join("README.md"), b"# hello\n").unwrap();
    fs::write(top.join("src/main.rs"), data(10_000, 1)).unwrap();
    fs::write(top.join("src/deep/big.bin"), data(700_000, 2)).unwrap();
    fs::write(top.join("src/zero"), b"").unwrap();
    fs::write(top.join("Résumé ✓.txt"), data(3_000, 3)).unwrap();
    fs::write(top.join("run.sh"), b"#!/bin/sh\necho hi\n").unwrap();
    fs::set_permissions(top.join("run.sh"), fs::Permissions::from_mode(0o755)).unwrap();
    std::os::unix::fs::symlink("README.md", top.join("link")).unwrap();
    top
}

/// Every regular file under `dir`, by relative path, with its bytes.
fn files(dir: &Path) -> Vec<(String, Vec<u8>)> {
    fn walk(base: &Path, dir: &Path, out: &mut Vec<(String, Vec<u8>)>) {
        for e in fs::read_dir(dir).unwrap().flatten() {
            let p = e.path();
            let m = fs::symlink_metadata(&p).unwrap();
            if m.is_dir() {
                walk(base, &p, out);
            } else if m.is_file() {
                out.push((p.strip_prefix(base).unwrap().to_string_lossy().into_owned(), fs::read(&p).unwrap()));
            }
        }
    }
    let mut out = Vec::new();
    walk(dir, dir, &mut out);
    out.sort();
    out
}

#[test]
fn parallel_deflate_reads_back_as_one_stream() {
    let input = data(1_000_003, 9);
    for level in [1, 6, 9] {
        let mut out = Vec::new();
        let mut w = pardeflate::ParDeflate::new(&mut out, level);
        // Odd write sizes cross the block edges anywhere.
        for c in input.chunks(77_777) {
            w.write_all(c).unwrap();
        }
        let (_, crc, size) = w.finish().unwrap();
        assert_eq!((crc, size), (crc32fast::hash(&input), input.len() as u64));
        let mut back = Vec::new();
        flate2::read::DeflateDecoder::new(&out[..]).read_to_end(&mut back).unwrap();
        assert!(back == input, "level {level}");
    }
    let mut gz = pardeflate::ParGz::new(Vec::new(), 6).unwrap();
    gz.write_all(&input).unwrap();
    let gz = gz.finish().unwrap();
    let mut back = Vec::new();
    flate2::read::GzDecoder::new(&gz[..]).read_to_end(&mut back).unwrap();
    assert!(back == input);
    // Nothing in: still a valid, empty stream.
    let empty = pardeflate::ParGz::new(Vec::new(), 6).unwrap().finish().unwrap();
    let mut back = Vec::new();
    flate2::read::GzDecoder::new(&empty[..]).read_to_end(&mut back).unwrap();
    assert!(back.is_empty());
}

#[test]
fn every_format_round_trips() {
    let t = Tmp::new("round");
    let src = tree(&t.0);
    let want = files(&src);
    for format in Format::ALL {
        let run = Run::new();
        let out = t.0.join(format!("Project.{}", format.ext()));
        compress(std::slice::from_ref(&src), &out, format, Level::Normal, &run.ctl()).unwrap();
        assert_eq!(run.done.load(Ordering::Relaxed), run.total.load(Ordering::Relaxed), "{format:?}");
        // No working file left beside it.
        assert!(fs::read_dir(&t.0).unwrap().flatten().all(|e| !e.file_name().to_string_lossy().contains("ferrox-part")));

        let idx = index(&out, None).unwrap();
        let names: Vec<&str> = idx.children("Project").map(|m| m.name()).collect();
        for n in ["README.md", "src", "empty", "run.sh", "Résumé ✓.txt"] {
            assert!(names.contains(&n), "{format:?}: {n} not in {names:?}");
        }
        let big = idx.members.iter().find(|m| m.path == "Project/src/deep/big.bin").unwrap();
        assert_eq!(big.size, 700_000, "{format:?}");
        assert!(idx.children("").all(|m| m.path == "Project"), "{format:?}");

        let dest = t.0.join(format!("out-{}", format.ext()));
        fs::create_dir(&dest).unwrap();
        let run = Run::new();
        let made = extract(&out, &Selection::default(), &dest, Place::Smart, None, &run.ctl()).unwrap();
        // One folder at the top: it lands as itself.
        assert_eq!(made, vec![dest.join("Project")], "{format:?}");
        let got = files(&made[0]);
        let names = |v: &[(String, Vec<u8>)]| v.iter().map(|(n, d)| format!("{n}:{}", d.len())).collect::<Vec<_>>();
        assert!(got == want, "{format:?}: contents differ: {:?} vs {:?}", names(&got), names(&want));
        assert!(made[0].join("empty").is_dir(), "{format:?}");
        let mode = fs::metadata(made[0].join("run.sh")).unwrap().permissions().mode();
        if format != Format::SevenZ {
            assert!(mode & 0o111 != 0, "{format:?}: run.sh lost its exec bit");
        }
        // Links aren't made from archives.
        assert!(fs::symlink_metadata(made[0].join("link")).map_or(true, |m| !m.file_type().is_symlink()), "{format:?}");
        // No working folder left.
        assert_eq!(fs::read_dir(&dest).unwrap().count(), 1, "{format:?}");
    }
}

#[test]
fn our_zips_read_in_another_reader() {
    let t = Tmp::new("interop");
    let src = tree(&t.0);
    let out = t.0.join("p.zip");
    let run = Run::new();
    compress(std::slice::from_ref(&src), &out, Format::Zip, Level::Best, &run.ctl()).unwrap();
    let mut z = zip::ZipArchive::new(File::open(&out).unwrap()).unwrap();
    let mut big = Vec::new();
    z.by_name("Project/src/deep/big.bin").unwrap().read_to_end(&mut big).unwrap();
    assert!(big == data(700_000, 2));
    // UTF-8 names (flag bit 11) are read as such.
    assert_eq!(z.by_name("Project/Résumé ✓.txt").unwrap().size(), 3_000);
    let f = z.by_name("Project/run.sh").unwrap();
    assert_eq!(f.unix_mode().map(|m| m & 0o777), Some(0o755));
}

#[test]
fn several_items_go_into_a_folder_and_nothing_is_overwritten() {
    let t = Tmp::new("smart");
    fs::write(t.0.join("a.txt"), b"a").unwrap();
    fs::write(t.0.join("b.txt"), b"b").unwrap();
    let out = t.0.join("pair.zip");
    let run = Run::new();
    compress(&[t.0.join("a.txt"), t.0.join("b.txt")], &out, Format::Zip, Level::Fast, &run.ctl()).unwrap();
    let dest = t.0.join("dest");
    fs::create_dir(&dest).unwrap();
    fs::create_dir(dest.join("pair")).unwrap();
    let made = extract(&out, &Selection::default(), &dest, Place::Smart, None, &run.ctl()).unwrap();
    assert_eq!(made, vec![dest.join("pair (2)")]);
    assert_eq!(fs::read(dest.join("pair (2)/a.txt")).unwrap(), b"a");
    assert_eq!(fs::read_dir(dest.join("pair")).unwrap().count(), 0, "the folder already there is untouched");
    // Plain: the items themselves, beside a file of the same name.
    fs::write(dest.join("a.txt"), b"mine").unwrap();
    let made = extract(&out, &Selection::default(), &dest, Place::Plain, None, &run.ctl()).unwrap();
    assert_eq!(fs::read(dest.join("a.txt")).unwrap(), b"mine");
    assert!(made.contains(&dest.join("a (2).txt")) && made.contains(&dest.join("b.txt")), "{made:?}");
}

#[test]
fn a_selection_lands_without_its_folders() {
    let t = Tmp::new("sel");
    let src = tree(&t.0);
    for format in [Format::Zip, Format::TarZst] {
        let out = t.0.join(format!("p.{}", format.ext()));
        let run = Run::new();
        compress(std::slice::from_ref(&src), &out, format, Level::Fast, &run.ctl()).unwrap();
        let dest = t.0.join(format!("d-{}", format.ext()));
        fs::create_dir(&dest).unwrap();
        let sel = Selection { members: Some(vec!["Project/src/deep".into(), "Project/README.md".into()]), base: "Project".into() };
        let mut made = extract(&out, &sel, &dest, Place::Plain, None, &run.ctl()).unwrap();
        made.sort();
        assert_eq!(made, vec![dest.join("README.md"), dest.join("src")], "{format:?}");
        assert!(dest.join("src/deep/big.bin").is_file());
        assert!(!dest.join("src/main.rs").exists(), "{format:?}: took more than was chosen");
        let idx = index(&out, None).unwrap();
        assert_eq!(idx.size_of(&["Project/src/deep".into()]), 700_000);
    }
}

#[test]
fn names_that_climb_out_are_refused() {
    let t = Tmp::new("evil");
    let out = t.0.join("evil.tar");
    {
        let mut b = tar::Builder::new(File::create(&out).unwrap());
        for name in ["ok.txt", "../escaped.txt", "a/../../escaped2.txt"] {
            let mut h = tar::Header::new_gnu();
            h.set_size(2);
            h.set_mode(0o644);
            h.set_entry_type(tar::EntryType::Regular);
            // Written raw: the builder itself refuses `..`.
            h.as_gnu_mut().unwrap().name[..name.len()].copy_from_slice(name.as_bytes());
            h.set_cksum();
            b.append(&h, &b"hi"[..]).unwrap();
        }
        let mut h = tar::Header::new_gnu();
        h.set_entry_type(tar::EntryType::Symlink);
        h.set_size(0);
        b.append_link(&mut h, "sneaky", "/etc").unwrap();
        b.finish().unwrap();
    }
    let idx = index(&out, None).unwrap();
    assert_eq!(idx.refused, 2);
    assert!(idx.members.iter().all(|m| !m.path.contains("..")));
    let dest = t.0.join("in");
    fs::create_dir(&dest).unwrap();
    let run = Run::new();
    extract(&out, &Selection::default(), &dest, Place::Smart, None, &run.ctl()).unwrap();
    assert!(!t.0.join("escaped.txt").exists() && !t.0.join("escaped2.txt").exists());
    assert!(dest.join("evil/ok.txt").is_file() || dest.join("ok.txt").is_file());
    assert!(fs::symlink_metadata(dest.join("evil/sneaky")).is_err());
    assert_eq!(clean("/abs/x"), Some("abs/x".into()));
    assert_eq!(clean("a\\..\\b"), None);
    assert_eq!(clean("./a//b/"), Some("a/b".into()));
}

#[test]
fn a_cancel_leaves_nothing() {
    let t = Tmp::new("cancel");
    let src = tree(&t.0);
    let out = t.0.join("p.zip");
    let run = Run::new();
    compress(std::slice::from_ref(&src), &out, Format::Zip, Level::Fast, &run.ctl()).unwrap();
    let dest = t.0.join("d");
    fs::create_dir(&dest).unwrap();
    let stop = Run::new();
    stop.cancel.store(true, Ordering::Relaxed);
    assert_eq!(extract(&out, &Selection::default(), &dest, Place::Smart, None, &stop.ctl()).unwrap_err(), Error::Cancelled);
    assert_eq!(fs::read_dir(&dest).unwrap().count(), 0);
    let again = t.0.join("q.7z");
    assert_eq!(compress(std::slice::from_ref(&src), &again, Format::SevenZ, Level::Fast, &stop.ctl()).unwrap_err(), Error::Cancelled);
    assert!(!again.exists());
    assert!(fs::read_dir(&t.0).unwrap().flatten().all(|e| !e.file_name().to_string_lossy().contains("ferrox-part")));
}

#[test]
fn single_files_and_names() {
    let t = Tmp::new("single");
    let gz = t.0.join("notes.txt.gz");
    let mut e = flate2::write::GzEncoder::new(File::create(&gz).unwrap(), flate2::Compression::default());
    e.write_all(&data(5000, 4)).unwrap();
    e.finish().unwrap();
    let idx = index(&gz, None).unwrap();
    assert_eq!((idx.members[0].path.as_str(), idx.members[0].size), ("notes.txt", 5000));
    let run = Run::new();
    let made = extract(&gz, &Selection::default(), &t.0, Place::Smart, None, &run.ctl()).unwrap();
    assert_eq!(made, vec![t.0.join("notes.txt")]);
    assert_eq!(fs::read(&made[0]).unwrap(), data(5000, 4));

    assert_eq!(stem("Photos.TAR.GZ"), "Photos");
    assert_eq!(kind_of_name("a.tgz"), Some(Kind::Tar(Codec::Gz)));
    assert_eq!(kind_of_name(".zip"), None);
    assert!(!is_archive("report.pdf"));
    assert_eq!(split(&gz.join("notes.txt")), Some((gz.clone(), "notes.txt".into())));
    assert_eq!(split(&gz), None, "an archive itself isn't inside one");
    assert_eq!(split(&t.0.join("plain/file")), None);
}

/// Times every format on a real folder: `FERROX_BENCH_DIR=… cargo test --release -p ferrox-fs bench -- --ignored --nocapture`.
#[test]
#[ignore = "a benchmark"]
fn bench() {
    let Some(src) = std::env::var_os("FERROX_BENCH_DIR").map(PathBuf::from) else { return };
    let t = Tmp::new("bench");
    for format in Format::ALL {
        let out = t.0.join(format!("bench.{}", format.ext()));
        let run = Run::new();
        let start = std::time::Instant::now();
        compress(std::slice::from_ref(&src), &out, format, Level::Normal, &run.ctl()).unwrap();
        let packed = start.elapsed();
        let size = fs::metadata(&out).unwrap().len();
        let dest = t.0.join(format!("x-{}", format.ext()));
        fs::create_dir(&dest).unwrap();
        let start = std::time::Instant::now();
        extract(&out, &Selection::default(), &dest, Place::Smart, None, &run.ctl()).unwrap();
        let unpacked = start.elapsed();
        let start = std::time::Instant::now();
        let n = index(&out, None).unwrap().members.len();
        println!(
            "{:8} compress {:6.2}s  extract {:6.2}s  list {:6.3}s  {:>5} MB  ({n} items)",
            format.ext(),
            packed.as_secs_f64(),
            unpacked.as_secs_f64(),
            start.elapsed().as_secs_f64(),
            size >> 20
        );
        fs::remove_dir_all(&dest).unwrap();
        if let Some(keep) = std::env::var_os("FERROX_BENCH_KEEP") {
            fs::copy(&out, Path::new(&keep).join(out.file_name().unwrap())).unwrap();
        }
        fs::remove_file(&out).unwrap();
    }
}

/// Reads archives other programs made of `FERROX_INTEROP_SRC` (each holding it at the top)
/// from `FERROX_INTEROP_DIR`, and checks every file: `-- --ignored interop --nocapture`.
#[test]
#[ignore = "needs archives made by other programs"]
fn interop() {
    let (Some(dir), Some(src)) = (std::env::var_os("FERROX_INTEROP_DIR"), std::env::var_os("FERROX_INTEROP_SRC")) else { return };
    let want = files(Path::new(&src));
    for e in fs::read_dir(dir).unwrap().flatten() {
        let t = Tmp::new("interop-x");
        let run = Run::new();
        let made = extract(&e.path(), &Selection::default(), &t.0, Place::Smart, None, &run.ctl()).unwrap();
        assert!(files(&made[0]) == want, "{}", e.path().display());
        println!("{}: ok", e.file_name().to_string_lossy());
    }
}

#[test]
fn leftovers_of_a_killed_ferrox_are_swept() {
    let t = Tmp::new("sweep");
    let src = t.0.join("src");
    fs::create_dir(&src).unwrap();
    fs::write(src.join("a.txt"), b"a").unwrap();
    let zip = t.0.as_path().join("a.zip");
    let (cancel, done, total) = (AtomicBool::new(false), AtomicU64::new(0), AtomicU64::new(0));
    let ctl = Ctl { cancel: &cancel, done: &done, total: &total };
    compress(&[src.join("a.txt")], &zip, Format::Zip, Level::Fast, &ctl).unwrap();
    // A process id that is not running (beyond the kernel's pid range), and our own.
    let dead = t.0.as_path().join(".ferrox-unpacking-4999999-0");
    let dead_part = t.0.as_path().join(".b.zip.4999999.ferrox-part");
    let ours = t.0.as_path().join(format!(".ferrox-unpacking-{}-77", std::process::id()));
    let stranger = t.0.as_path().join(".ferrox-unpacking-notapid-0");
    for d in [&dead, &ours, &stranger] {
        fs::create_dir(d).unwrap();
    }
    fs::write(&dead_part, b"half").unwrap();
    extract(&zip, &Selection::default(), t.0.as_path(), Place::Smart, None, &ctl).unwrap();
    assert!(!dead.exists() && !dead_part.exists());
    assert!(ours.exists() && stranger.exists());
}

#[test]
fn a_volume_set_is_named_after_the_set() {
    assert_eq!(stem("photos.part1.rar"), "photos");
    assert_eq!(stem("photos.PART02.rar"), "photos");
    assert_eq!(stem("my.party.rar"), "my.party");
    assert_eq!(stem(".part1.rar"), ".part1");
    assert_eq!(stem("report.tar.gz"), "report");
}
