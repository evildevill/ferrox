use super::*;
use crate::testutil::TempDir;
use std::fs;

/// `n` bytes that differ with `seed`.
fn data(n: usize, seed: u64) -> Vec<u8> {
    let mut x = seed.wrapping_mul(0x9E37_79B9_7F4A_7C15) | 1;
    (0..n)
        .map(|_| {
            x ^= x << 13;
            x ^= x >> 7;
            x ^= x << 17;
            x as u8
        })
        .collect()
}

fn put(root: &Path, rel: &str, bytes: &[u8]) -> PathBuf {
    let p = root.join(rel);
    fs::create_dir_all(p.parent().unwrap()).unwrap();
    fs::write(&p, bytes).unwrap();
    p
}

fn opts(home: &Path, now: i64) -> Options {
    Options {
        root: home.to_path_buf(),
        home: Some(home.to_path_buf()),
        downloads: Some(home.join("Downloads")),
        trash: Some(home.join(".local/share/Trash")),
        cache_lists: vec![home.join(".cache")],
        cache_items: vec![home.join(".npm/_cacache")],
        now,
        threads: 3,
    }
}

fn kinds(r: &Report) -> Vec<CleanKind> {
    r.cleanup.iter().map(|s| s.kind).collect()
}

fn items(r: &Report, k: CleanKind) -> Vec<&CleanItem> {
    r.cleanup.iter().filter(|s| s.kind == k).flat_map(|s| &s.items).collect()
}

fn home_tree() -> TempDir {
    let t = TempDir::new("storage");
    let h = t.path();
    let mb = 1 << 20;
    let photo = data(2 * mb, 1);
    put(h, "Pictures/a.jpg", &photo);
    put(h, "Pictures/Old/a copy.jpg", &photo); // a duplicate
    fs::hard_link(h.join("Pictures/a.jpg"), h.join("Pictures/a-link.jpg")).unwrap(); // the same file
    put(h, "Pictures/b.jpg", &data(2 * mb, 2)); // same size, other contents
    put(h, "Videos/clip.mp4", &data(3 * mb, 3));
    put(h, "Music/song.flac", &data(mb, 4));
    put(h, "Documents/cv.pdf", &data(10_000, 5));
    put(h, ".cache/browser/blob", &data(2 * mb, 6));
    put(h, ".config/App/Cache/data", &data(2 * mb, 7));
    put(h, ".config/App/settings.json", b"{}");
    put(h, "proj/src/main.rs", b"fn main() {}");
    put(h, "proj/node_modules/dep/index.js", &data(2 * mb, 8));
    put(h, "proj/target/CACHEDIR.TAG", b"Signature: 8a477f597d28d172789f06886806bc55");
    put(h, "proj/target/debug/app", &data(2 * mb, 9));
    put(h, "Downloads/tool.deb", &data(mb, 10));
    put(h, "Downloads/pack.zip", &data(mb, 11));
    put(h, "Downloads/pack/readme.txt", b"hi");
    put(h, ".local/share/Trash/files/gone.bin", &data(mb, 12));
    put(h, "Downloads/Some Game/Game.exe", &data(10_000, 13));
    put(h, "Downloads/Some Game/data/level1.dat", &data(mb, 14));
    std::os::unix::fs::symlink("/usr", h.join("usr-link")).unwrap();
    t
}

#[test]
fn files_are_sorted_into_categories_by_place_and_type() {
    let t = home_tree();
    let r = scan(&opts(t.path(), now()), &Progress::default()).unwrap();
    let mb = 1u64 << 20;
    let at_least = |c: Category, n: u64| assert!(r.category(c).bytes >= n, "{c:?}: {}", r.category(c).bytes);
    at_least(Category::Images, 6 * mb);
    assert!(r.category(Category::Images).bytes < 7 * mb, "a hard link is counted once");
    at_least(Category::Videos, 3 * mb);
    at_least(Category::Music, mb);
    at_least(Category::Caches, 4 * mb); // ~/.cache and an app's Cache folder
    at_least(Category::Build, 4 * mb); // node_modules and a tagged target
    at_least(Category::Installers, mb);
    at_least(Category::Trash, mb);
    assert!(r.category(Category::AppData).files >= 1); // settings.json
    // A game's folder is the game's, data and all.
    let game = r.category(Category::Installers).largest.iter().any(|f| f.path.ends_with("Some Game/data/level1.dat"));
    assert!(game, "{:?}", r.category(Category::Installers).largest);
    assert_eq!(r.category(Category::System).bytes, 0);
    let sum: u64 = r.categories.iter().map(|c| c.bytes).sum();
    assert_eq!(sum, r.bytes);
    assert_eq!(r.tree.node(Tree::ROOT).bytes, r.bytes);
    // The link to /usr was not followed.
    assert!(r.tree.find(&t.path().join("usr-link")).is_none());
    assert_eq!(r.largest[0].path, t.path().join("Videos/clip.mp4"));
}

#[test]
fn everything_just_made_is_recent_and_located() {
    let t = home_tree();
    let r = scan(&opts(t.path(), now()), &Progress::default()).unwrap();
    assert_eq!(r.recent.bytes, r.bytes);
    assert!(!r.recent.hotspots.is_empty());
    let total: u64 = r.recent.hotspots.iter().map(|h| h.1).sum();
    assert!(total <= r.recent.bytes);
    // Pictures has the most new bytes among the top folders (6 MB), so it is a hotspot.
    assert!(r.recent.hotspots.iter().any(|(p, _)| p.starts_with(t.path().join("Pictures"))), "{:?}", r.recent.hotspots);
    // A month later, nothing is.
    let later = scan(&opts(t.path(), now() + 30 * DAY), &Progress::default()).unwrap();
    assert_eq!(later.recent.bytes, 0);
}

#[test]
fn cleanup_finds_trash_caches_builds_installers_extracted_and_duplicates() {
    let t = home_tree();
    let h = t.path();
    let r = scan(&opts(h, now() + 30 * DAY), &Progress::default()).unwrap();
    let k = kinds(&r);
    for want in [CleanKind::Trash, CleanKind::Caches, CleanKind::Build, CleanKind::Installers, CleanKind::Extracted, CleanKind::Duplicates]
    {
        assert!(k.contains(&want), "{want:?} missing from {k:?}");
    }
    let paths = |k| items(&r, k).iter().map(|i| i.path.clone()).collect::<Vec<_>>();
    assert_eq!(paths(CleanKind::Trash), [h.join(".local/share/Trash")]);
    let caches = paths(CleanKind::Caches);
    assert!(caches.contains(&h.join(".cache/browser")) && caches.contains(&h.join(".config/App/Cache")), "{caches:?}");
    let builds = paths(CleanKind::Build);
    assert!(builds.contains(&h.join("proj/node_modules")) && builds.contains(&h.join("proj/target")), "{builds:?}");
    assert_eq!(paths(CleanKind::Installers), [h.join("Downloads/tool.deb")]);
    assert_eq!(paths(CleanKind::Extracted), [h.join("Downloads/pack.zip")]);
    // One group: the photo and its copy (b.jpg has the same size, other contents). One is kept.
    let dups = items(&r, CleanKind::Duplicates);
    assert_eq!(dups.len(), 2, "{dups:?}");
    assert_eq!(dups.iter().filter(|d| d.pick).count(), 1);
    assert!(dups.iter().all(|d| d.path.starts_with(h.join("Pictures"))));
    // Caches and builds are deleted for good; the rest goes to the Trash.
    assert_eq!(CleanKind::Caches.removal(), Removal::Delete);
    assert_eq!(CleanKind::Duplicates.removal(), Removal::Trash);
}

#[test]
fn forgetting_cleaned_files_updates_totals_and_duplicate_groups() {
    let t = home_tree();
    let h = t.path();
    let mut r = scan(&opts(h, now() + 30 * DAY), &Progress::default()).unwrap();
    let before = r.bytes;
    let copy = items(&r, CleanKind::Duplicates).into_iter().find(|d| d.pick).unwrap().path.clone();
    fs::remove_file(&copy).unwrap();
    let freed = r.forget(&|p| p.symlink_metadata().is_err());
    assert!(freed >= 2 << 20);
    assert_eq!(r.bytes, before - freed);
    assert!(!kinds(&r).contains(&CleanKind::Duplicates), "a lone file is no duplicate");
}

#[test]
fn a_cancelled_scan_gives_nothing() {
    let t = home_tree();
    let p = Progress::default();
    p.cancel.store(true, Relaxed);
    assert!(scan(&opts(t.path(), now()), &p).is_none());
}

#[test]
fn a_folder_inside_home_starts_with_the_right_place() {
    let o = opts(Path::new("/home/u"), 0);
    let at = |root: &str| Options { root: PathBuf::from(root), ..o.clone() }.root_place();
    assert_eq!(at("/home/u"), Place::User);
    assert_eq!(at("/home/u/.config/x"), Place::Hidden);
    assert_eq!(at("/home/u/.cache/x"), Place::Cache);
    assert_eq!(at("/"), Place::System);
    assert_eq!(at("/media/u/usb"), Place::User);
    assert_eq!(archive_stem("photos.tar.gz"), Some("photos"));
    assert_eq!(archive_stem("notes.txt"), None);
}

/// Scans your home folder and prints the time and what it found. Run with `--ignored --nocapture`.
#[test]
#[ignore]
fn bench_home() {
    let o = Options::for_root(dirs::home_dir().unwrap());
    let t = Instant::now();
    let r = scan_with(&o, &Progress::default(), &mut |_| println!("counted in {:?}", t.elapsed())).unwrap();
    println!("{} files, {} folders, {} in {:?}", r.files, r.dirs, ferrox_core::format::size(r.bytes), r.took);
    for c in Category::ALL {
        println!("{:>18} {:>10}", c.label(), ferrox_core::format::size(r.category(c).bytes));
    }
    for s in &r.cleanup {
        println!("{:?}: {} items, {}", s.kind, s.items.len(), ferrox_core::format::size(s.bytes()));
    }
}
