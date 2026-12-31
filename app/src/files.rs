//! What is on the disk: preferences and shows, folders with media, and looking for or copying the files of a show.
use serde_json::Value;
use std::collections::HashMap;
use std::io::Read;
use std::path::{Path, PathBuf};

const VIDEO: &[&str] = &["mov", "mp4", "m4v", "webm", "mkv", "avi", "mpg"];
const IMAGE: &[&str] = &["png", "jpg", "jpeg", "gif", "webp", "bmp", "heic"];
const AUDIO: &[&str] = &["wav", "mp3", "aif", "aiff", "m4a", "flac", "ogg"];

/// The endings of a kind of file; of all media for any other word.
pub fn endings(kind: &str) -> Vec<&'static str> {
    match kind {
        "video" => VIDEO.to_vec(),
        "image" => IMAGE.to_vec(),
        "audio" => AUDIO.to_vec(),
        _ => [VIDEO, IMAGE, AUDIO].concat(),
    }
}

pub fn kind(p: &Path) -> Option<&'static str> {
    let ext = p.extension()?.to_string_lossy().to_lowercase();
    ["video", "image", "audio"].into_iter().find(|k| endings(k).contains(&&*ext))
}

pub fn home() -> PathBuf {
    std::env::var_os("HOME").or_else(|| std::env::var_os("USERPROFILE")).map(PathBuf::from).unwrap_or_default()
}

fn hidden(p: &Path) -> bool {
    p.file_name().is_none_or(|n| n.to_string_lossy().starts_with('.'))
}

pub fn safe(name: &str) -> String {
    let s: String = name.chars().map(|c| if c.is_alphanumeric() || " -_".contains(c) { c } else { '_' }).collect();
    if s.trim().is_empty() { "Untitled".into() } else { s.trim().into() }
}

/// An Advanced Output file of Resolume. `Preferences/AdvancedOutput.xml` often only names the preset in use: then
/// that preset is read, from the Presets folder beside it.
pub fn advanced_output(path: &Path) -> Result<String, String> {
    let read = |p: &Path| std::fs::read_to_string(p).map_err(|e| format!("{}: {e}", p.display()));
    let text = read(path)?;
    let Some(name) = crate::rules::resolume::preset_named(&text) else { return Ok(text) };
    let root = path.parent().and_then(Path::parent).unwrap_or(Path::new(""));
    read(&root.join("Presets/Advanced Output").join(format!("{name}.xml"))).map_err(|e| format!("this file only names the preset \"{name}\", which can't be read ({e})"))
}

// ---------- preferences and shows ----------
/// A saved show in the list.
#[derive(Clone, Debug, PartialEq)]
pub struct Saved {
    pub name: String,
    pub path: PathBuf,
}

/// Where preferences and shows are kept. Without a folder (check runs) nothing is read or written.
#[derive(Clone, Default)]
pub struct Store {
    pub dir: Option<PathBuf>,
}

const SETTINGS: &str = "Preferences/settings.json";
const SCREENS: &str = "Preferences/advanced_output.json";
const AUTOSAVE: &str = "Compositions/.autosave.json";

fn read(p: &Path) -> Result<Value, String> {
    let text = std::fs::read_to_string(p).map_err(|e| format!("Can't read {}: {e}", p.display()))?;
    serde_json::from_str(&text).map_err(|e| format!("{} is damaged: {e}", p.display()))
}

/// The old file stays whole until the new one is complete.
fn write(p: &Path, text: &str) -> Result<(), String> {
    let new = p.with_extension("new");
    let dir = p.parent().unwrap_or(Path::new("."));
    std::fs::create_dir_all(dir).and_then(|_| std::fs::write(&new, text)).and_then(|_| std::fs::rename(&new, p)).map_err(|e| format!("Can't write {}: {e}", p.display()))
}

impl Store {
    pub fn user() -> Self {
        Store { dir: Some(home().join("Documents/Arena Mixer")) }
    }

    pub fn settings(&self) -> Option<Result<Value, String>> {
        self.preference(SETTINGS)
    }

    /// The setup of Advanced Output.
    pub fn screens(&self) -> Option<Result<Value, String>> {
        self.preference(SCREENS)
    }

    fn preference(&self, file: &str) -> Option<Result<Value, String>> {
        let p = self.dir.as_ref().map(|d| d.join(file)).filter(|p| p.is_file())?;
        Some(read(&p).inspect_err(|_| {
            // what can't be read is put aside, so saving doesn't wipe it out
            let _ = std::fs::rename(&p, p.with_extension("damaged.json"));
        }))
    }

    pub fn save_settings(&self, v: &Value) -> Result<(), String> {
        let Some(d) = &self.dir else { return Ok(()) };
        write(&d.join(SETTINGS), &serde_json::to_string_pretty(v).map_err(|e| e.to_string())?)
    }

    pub fn save_screens(&self, v: &Value) -> Result<(), String> {
        let Some(d) = &self.dir else { return Ok(()) };
        write(&d.join(SCREENS), &serde_json::to_string_pretty(v).map_err(|e| e.to_string())?)
    }

    pub fn autosave(&self) -> Option<Value> {
        read(&self.dir.as_ref()?.join(AUTOSAVE)).ok()
    }

    /// Unsaved work; none when there is nothing unsaved any more.
    pub fn save_autosave(&self, v: Option<&Value>) -> Result<(), String> {
        let Some(d) = &self.dir else { return Ok(()) };
        match v {
            Some(v) => write(&d.join(AUTOSAVE), &v.to_string()),
            None => {
                let _ = std::fs::remove_file(d.join(AUTOSAVE));
                Ok(())
            }
        }
    }

    /// The names of what is saved in a folder of the preferences ("Shortcuts/MIDI").
    pub fn presets(&self, folder: &str) -> Vec<String> {
        let files = self.dir.iter().flat_map(|d| std::fs::read_dir(d.join("Preferences").join(folder)).into_iter().flatten().flatten()).map(|e| e.path());
        let names: std::collections::BTreeSet<String> = files.filter(|p| p.extension().is_some_and(|x| x == "json") && !hidden(p)).filter_map(|p| Some(p.file_stem()?.to_string_lossy().into())).collect();
        names.into_iter().collect()
    }

    pub fn load_preset(&self, folder: &str, name: &str) -> Result<Value, String> {
        let file = |d: &PathBuf| d.join("Preferences").join(folder).join(format!("{}.json", safe(name)));
        let p = self.dir.as_ref().map(file).filter(|p| p.is_file()).ok_or_else(|| format!("{name} isn't there any more."))?;
        read(&p)
    }

    /// The folder for presets, made when it isn't there.
    pub fn preset_folder(&self, folder: &str) -> Result<PathBuf, String> {
        let d = self.dir.as_ref().ok_or("Nothing is saved in a check run.")?.join("Preferences").join(folder);
        std::fs::create_dir_all(&d).map_err(|e| e.to_string())?;
        Ok(d)
    }

    pub fn save_preset(&self, folder: &str, name: &str, v: &Value) -> Result<PathBuf, String> {
        let p = self.preset_folder(folder)?.join(format!("{}.json", safe(name)));
        write(&p, &serde_json::to_string_pretty(v).map_err(|e| e.to_string())?)?;
        Ok(p)
    }

    pub fn delete_preset(&self, folder: &str, name: &str) -> Result<(), String> {
        std::fs::remove_file(self.preset_folder(folder)?.join(format!("{}.json", safe(name)))).map_err(|e| e.to_string())
    }

    fn show(&self, name: &str) -> Option<PathBuf> {
        Some(self.dir.as_ref()?.join("Compositions").join(format!("{}.json", safe(name))))
    }

    pub fn has(&self, name: &str) -> bool {
        self.show(name).is_some_and(|p| p.is_file())
    }

    pub fn save_show(&self, name: &str, v: &Value) -> Result<PathBuf, String> {
        let p = self.show(name).ok_or("Nothing is saved in a check run.")?;
        write(&p, &serde_json::to_string_pretty(v).map_err(|e| e.to_string())?)?;
        Ok(p)
    }

    pub fn load_show(&self, name: &str) -> Result<Value, String> {
        let s = self.shows().into_iter().find(|s| s.name == safe(name)).ok_or_else(|| format!("{name} isn't there any more."))?;
        read(&s.path)
    }

    pub fn read_show(s: &Saved) -> Result<Value, String> {
        read(&s.path)
    }

    pub fn delete_show(&self, name: &str) -> Result<(), String> {
        std::fs::remove_file(self.show(name).ok_or("There is no folder.")?).map_err(|e| e.to_string())
    }

    /// By name.
    pub fn shows(&self) -> Vec<Saved> {
        let files = self.dir.iter().flat_map(|d| std::fs::read_dir(d.join("Compositions")).into_iter().flatten().flatten()).map(|e| e.path());
        let files = files.filter(|p| p.extension().is_some_and(|x| x == "json") && !hidden(p));
        let mut all: Vec<Saved> = files.map(|path| Saved { name: path.file_stem().unwrap_or_default().to_string_lossy().into(), path }).collect();
        all.sort_by_key(|s| s.name.to_lowercase());
        all
    }
}

// ---------- folders ----------
#[derive(Clone, Debug, PartialEq)]
pub struct Entry {
    pub name: String,
    pub path: PathBuf,
    /// "video", "image" or "audio"; none for a folder.
    pub kind: Option<&'static str>,
}

/// The folders and media files in a folder, folders first.
pub fn list(dir: &Path) -> Result<Vec<Entry>, String> {
    let all = std::fs::read_dir(dir).map_err(|e| format!("Can't open {}: {e}", dir.display()))?;
    let mut all: Vec<Entry> = all.flatten().map(|e| e.path()).filter(|p| !hidden(p)).filter_map(|path| {
        let kind = kind(&path);
        let name = path.file_name()?.to_string_lossy().to_string();
        if path.is_dir() { Some(Entry { name, path, kind: None }) } else { kind.map(|_| Entry { name, path, kind }) }
    }).collect();
    all.sort_by_key(|e| (e.kind.is_some(), e.name.to_lowercase()));
    Ok(all)
}

/// The pictures of a folder in the order of their numbers.
pub fn sequence(dir: &Path) -> Vec<String> {
    let mut v: Vec<String> = list(dir).unwrap_or_default().into_iter().filter(|e| e.kind == Some("image")).map(|e| e.path.to_string_lossy().into()).collect();
    // frame2 comes before frame10
    v.sort_by_key(|p| (p.len(), p.to_lowercase()));
    v
}

/// Open a folder in the Finder (or the file manager).
pub fn open_folder(dir: &Path) -> Result<(), String> {
    let c = if cfg!(target_os = "macos") { "open" } else if cfg!(windows) { "explorer" } else { "xdg-open" };
    std::process::Command::new(c).arg(dir).spawn().map(|_| ()).map_err(|e| e.to_string())
}

/// Show a file in the Finder (or its folder in the file manager).
pub fn reveal(path: &Path) -> Result<(), String> {
    let mut c = if cfg!(target_os = "macos") {
        let mut c = std::process::Command::new("open");
        c.arg("-R").arg(path);
        c
    } else {
        let mut c = std::process::Command::new(if cfg!(windows) { "explorer" } else { "xdg-open" });
        c.arg(path.parent().unwrap_or(path));
        c
    };
    c.spawn().map(|_| ()).map_err(|e| e.to_string())
}

/// The displays page of the system's own settings.
pub fn display_settings() -> Result<(), String> {
    let (app, page) = match std::env::consts::OS {
        "macos" => ("open", "x-apple.systempreferences:com.apple.Displays-Settings.extension"),
        "windows" => ("explorer", "ms-settings:display"),
        _ => ("gnome-control-center", "display"),
    };
    std::process::Command::new(app).arg(page).spawn().map(|_| ()).map_err(|e| e.to_string())
}

// ---------- Media Manager ----------
/// Look for missing files (or folders of pictures) in a folder and what is in it: old path, new path. Of several with
/// the same name, the one whose folders are most like the old ones is taken.
pub fn find(dir: &Path, missing: &[String]) -> HashMap<String, String> {
    let end = |p: &Path| p.components().rev().map(|c| c.as_os_str().to_owned()).collect::<Vec<_>>();
    let wanted: Vec<_> = missing.iter().map(|m| (m, end(Path::new(m)))).collect();
    let mut best: HashMap<String, (usize, String)> = HashMap::new();
    let mut stack = vec![(dir.to_path_buf(), 0)];
    let mut seen = 0;
    while let Some((d, depth)) = stack.pop() {
        for p in std::fs::read_dir(&d).into_iter().flatten().flatten().map(|e| e.path()).filter(|p| !hidden(p)) {
            seen += 1;
            if seen > 200_000 {
                break;
            }
            let here = end(&p);
            for (old, parts) in wanted.iter().filter(|w| w.1.first() == here.first()) {
                let alike = parts.iter().zip(&here).take_while(|(a, b)| a == b).count();
                if best.get(*old).is_none_or(|b| b.0 < alike) {
                    best.insert(old.to_string(), (alike, p.to_string_lossy().into()));
                }
            }
            if depth < 8 && p.is_dir() {
                stack.push((p, depth + 1));
            }
        }
    }
    best.into_iter().map(|(old, (_, new))| (old, new)).collect()
}

fn same(a: &Path, b: &Path) -> bool {
    let compare = || -> std::io::Result<bool> {
        let (mut a, mut b) = (std::fs::File::open(a)?, std::fs::File::open(b)?);
        let mut left = a.metadata()?.len();
        if left != b.metadata()?.len() {
            return Ok(false);
        }
        let (mut x, mut y) = (vec![0; 1 << 20], vec![0; 1 << 20]);
        while left > 0 {
            let n = left.min(1 << 20) as usize;
            a.read_exact(&mut x[..n])?;
            b.read_exact(&mut y[..n])?;
            if x[..n] != y[..n] {
                return Ok(false);
            }
            left -= n as u64;
        }
        Ok(true)
    };
    compare().unwrap_or(false)
}

/// Copy the files of a show into one folder: old path, new path. A file that couldn't be copied isn't in it.
pub fn collect(paths: &[String], dest: &Path) -> Result<HashMap<String, String>, String> {
    std::fs::create_dir_all(dest).map_err(|e| e.to_string())?;
    let mut done = HashMap::new();
    for old in paths {
        let from = Path::new(old);
        let Some(name) = from.file_name() else { continue };
        let stem = from.file_stem().unwrap_or_default().to_string_lossy();
        let ext = from.extension().map(|e| format!(".{}", e.to_string_lossy())).unwrap_or_default();
        // another file with the same name gets a number; a copy that is already there is used
        let names = std::iter::once(name.to_string_lossy().to_string()).chain((2..).map(|n| format!("{stem} {n}{ext}")));
        let to = names.map(|n| dest.join(n)).find(|to| !to.exists() || to == from || (from.is_file() && same(from, to))).expect("the numbers don't end");
        let ok = to.exists() || if from.is_dir() {
            std::fs::create_dir_all(&to).is_ok() && sequence(from).iter().all(|p| std::fs::copy(p, to.join(Path::new(p).file_name().unwrap_or_default())).is_ok())
        } else {
            std::fs::copy(from, &to).inspect_err(|_| drop(std::fs::remove_file(&to))).is_ok()
        };
        if ok {
            done.insert(old.clone(), to.to_string_lossy().into());
        }
    }
    Ok(done)
}

#[cfg(test)]
pub mod tests {
    use super::*;
    use serde_json::json;

    /// An empty folder of its own for a test, removed at the end.
    pub struct Folder(pub PathBuf);
    impl Folder {
        pub fn new() -> Self {
            let p = std::env::temp_dir().join(format!("arena-test-{}-{}", std::process::id(), crate::rules::uid()));
            std::fs::create_dir_all(&p).unwrap();
            Folder(p)
        }
        pub fn file(&self, name: &str, text: &str) -> String {
            let p = self.0.join(name);
            std::fs::create_dir_all(p.parent().unwrap()).unwrap();
            std::fs::write(&p, text).unwrap();
            p.to_string_lossy().into()
        }
    }
    impl Drop for Folder {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn preferences_and_shows_are_saved_and_read_again() {
        let f = Folder::new();
        let s = Store { dir: Some(f.0.clone()) };
        assert!(s.settings().is_none() && s.autosave().is_none() && s.shows().is_empty());
        s.save_settings(&json!({ "primary": "new" })).unwrap();
        s.save_autosave(Some(&json!({ "a": 1 }))).unwrap();
        s.save_show("b", &json!({ "name": "b" })).unwrap();
        s.save_show("A", &json!({})).unwrap();
        assert_eq!(s.settings().unwrap().unwrap()["primary"], "new");
        assert_eq!(s.autosave().unwrap()["a"], 1);
        assert_eq!(s.load_show("b").unwrap()["name"], "b");
        assert_eq!(s.shows().iter().map(|s| s.name.as_str()).collect::<Vec<_>>(), ["A", "b"], "unsaved work isn't in the list");
        s.save_autosave(None).unwrap();
        s.delete_show("b").unwrap();
        assert!(s.autosave().is_none() && s.load_show("b").is_err() && s.delete_show("b").is_err());

        f.file("Preferences/settings.json", "{ half a fi");
        assert!(s.settings().unwrap().is_err());
        assert!(f.0.join("Preferences/settings.damaged.json").is_file());
        assert!(Store::default().save_show("x", &json!({})).is_err() && Store::default().shows().is_empty());
    }

    #[test]
    fn folders_and_sequences() {
        let f = Folder::new();
        for n in ["b.MOV", "a.wav", "frame10.png", "frame2.png", "notes.txt", ".hidden.mov", "Zoo/x.mp4"] {
            f.file(n, "");
        }
        assert_eq!(list(&f.0).unwrap().iter().map(|e| (e.name.as_str(), e.kind)).collect::<Vec<_>>(), [("Zoo", None), ("a.wav", Some("audio")), ("b.MOV", Some("video")), ("frame10.png", Some("image")), ("frame2.png", Some("image"))]);
        assert!(sequence(&f.0)[0].ends_with("frame2.png"));
        assert!(list(&f.0.join("none")).is_err());
    }

    #[test]
    fn missing_files_are_found_and_files_are_collected() {
        let f = Folder::new();
        let (a, b) = (f.file("moved/red/loop.mov", "red"), f.file("moved/blue/loop.mov", "eno"));
        let found = find(&f.0.join("moved"), &["/gone/blue/loop.mov".into(), "/gone/red/loop.mov".into(), "/gone/other.mov".into()]);
        assert_eq!((found.len(), &found["/gone/blue/loop.mov"], &found["/gone/red/loop.mov"]), (2, &b, &a));

        let dest = f.0.join("all");
        let list = [a.clone(), b.clone(), "/gone/x.mov".into()];
        let done = collect(&list, &dest).unwrap();
        assert_eq!(done.len(), 2);
        // the same length but not the same file
        assert_eq!((std::fs::read_to_string(&done[&a]).unwrap(), std::fs::read_to_string(&done[&b]).unwrap()), ("red".into(), "eno".into()));
        assert_eq!(collect(&list, &dest).unwrap(), done, "a second time nothing is copied again");
        assert_eq!(std::fs::read_dir(&dest).unwrap().count(), 2);
    }
}
