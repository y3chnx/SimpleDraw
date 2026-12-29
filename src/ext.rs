//! Extensions: builds Rust code to WebAssembly and runs it safely inside the app.
use simple_draw_sdk::{Canvas, Object};
use std::{fs, path::{Path, PathBuf}, process::Command, sync::mpsc};
use wasmi::{Config, Engine, Linker, Module, Store, StoreLimits, StoreLimitsBuilder};

const TARGET: &str = "wasm32-unknown-unknown";
const TEMPLATE_TOML: &str = include_str!("../example/Cargo.toml");
const TEMPLATE: &str = include_str!("template.rs");

/// Comments in templates from before the translation, and their English text
const OLD_COMMENTS: [(&str, &str); 10] = [
    ("// 드래그하는 동안 계속 호출됩니다. canvas에 그리면 화면에 바로 보입니다.", "// Called repeatedly while you drag. Whatever you draw on the canvas shows up right away."),
    ("//   canvas.start(), canvas.end()  드래그 시작점, 현재 점", "//   canvas.start(), canvas.end()  where the drag started, where it is now"),
    ("//   canvas.path                   지나간 모든 점", "//   canvas.path                   every point visited so far"),
    ("//   canvas.stroke, canvas.fill, canvas.width  패널에서 고른 색과 굵기", "//   canvas.stroke, canvas.fill, canvas.width  colors and width chosen in the panel"),
    ("//   canvas.line(점들)  rect(a, b)  circle(중심, 반지름)  polygon(a, b, 각의 수)", "//   canvas.line(points)  rect(a, b)  circle(center, radius)  polygon(a, b, sides)"),
    ("//   canvas.arrow(a, b)  text(위치, \"글\", 크기)  area(점들)", "//   canvas.arrow(a, b)  text(position, \"text\", size)  area(points)"),
    ("//   뒤에 .stroke(색) .fill(색) .width(굵기) .no_stroke() .no_fill() 를 붙일 수 있음", "//   Add .stroke(color) .fill(color) .width(w) .no_stroke() .no_fill() after any of them"),
    ("//   색은 [빨강, 초록, 파랑, 불투명도] (0~255) 또는 rainbow(0.0~1.0)", "//   A color is [red, green, blue, opacity] (0 to 255) or rainbow(0.0 to 1.0)"),
    ("// 예: 드래그한 크기만큼 별 그리기", "// Example: a star as big as the drag"),
    ("// 무지개 브러쉬: 지나간 길을 조각마다 다른 색으로 칠합니다.", "// Rainbow brush: draw each piece of the path in a different color."),
];

pub struct Ext {
    pub name: String,
    pub dir: PathBuf,
    /// False for font packs, which hold only fonts
    pub has_code: bool,
    /// Came from someone else and has not been approved for building yet
    pub untrusted: bool,
    module: Option<Module>,
}

impl Ext {
    pub fn ready(&self) -> bool {
        self.module.is_some()
    }

    pub fn run(&self, input: &Canvas) -> Result<Vec<Object>, String> {
        let module = self.module.as_ref().ok_or("build it first")?;
        self.call(module, input).map_err(|e| format!("Error in {}: {e}", self.name))
    }

    fn call(&self, module: &Module, input: &Canvas) -> Result<Vec<Object>, Box<dyn std::error::Error>> {
        // Limit memory and work so an extension stuck in a loop cannot freeze the app
        let limits = StoreLimitsBuilder::new().memory_size(256 << 20).build();
        let mut store = Store::<StoreLimits>::new(module.engine(), limits);
        store.limiter(|l| l);
        store.set_fuel(300_000_000)?;
        let inst = Linker::new(module.engine()).instantiate_and_start(&mut store, module)?;
        let mem = inst.get_memory(&store, "memory").ok_or("no memory export")?;
        let json = serde_json::to_vec(input)?;
        let ptr = inst.get_typed_func::<u32, u32>(&store, "rc_alloc")?.call(&mut store, json.len() as u32)?;
        mem.write(&mut store, ptr as usize, &json)?;
        let out = inst.get_typed_func::<(u32, u32), u64>(&store, "rc_draw")?.call(&mut store, (ptr, json.len() as u32))?;
        let (start, len) = ((out >> 32) as usize, out as u32 as usize);
        let bytes = mem.data(&store).get(start..start + len).ok_or("invalid result")?;
        Ok(serde_json::from_slice(bytes)?)
    }
}

pub struct Extensions {
    root: PathBuf,
    engine: Engine,
    pub list: Vec<Ext>,
    job: Option<(&'static str, mpsc::Receiver<Result<String, String>>)>,
}

/// Where the app keeps extensions
pub fn data_dir() -> PathBuf {
    dirs::data_dir().unwrap_or_else(|| ".".into()).join("SimpleDraw")
}

impl Extensions {
    pub fn new(root: PathBuf) -> Self {
        let mut config = Config::default();
        config.consume_fuel(true);
        let mut s = Self { root, engine: Engine::new(&config), list: vec![], job: None };
        if let Err(e) = s.setup() { eprintln!("Could not prepare the extensions folder: {e}") }
        s.reload();
        s
    }

    /// Write the current SDK; on first run also add the example (rainbow brush)
    fn setup(&self) -> std::io::Result<()> {
        write(&self.root.join("sdk/Cargo.toml"), include_bytes!("../sdk/Cargo.toml"))?;
        write(&self.root.join("sdk/src/lib.rs"), include_bytes!("../sdk/src/lib.rs"))?;
        let all = self.root.join("extensions");
        if !all.exists() {
            let dir = all.join("rainbow-brush");
            write(&dir.join("Cargo.toml"), TEMPLATE_TOML.as_bytes())?;
            write(&dir.join("src/lib.rs"), include_bytes!("../example/src/lib.rs"))?;
            write(&dir.join("extension.wasm"), include_bytes!("../example/extension.wasm"))?;
            self.import_old(&self.root.with_file_name("RustCanvas").join("extensions"))?;
        }
        // Extensions made before the app was translated still have the old Korean comments
        for d in fs::read_dir(&all).into_iter().flatten().flatten() {
            let file = d.path().join("src/lib.rs");
            let Ok(code) = fs::read_to_string(&file) else { continue };
            let new = OLD_COMMENTS.iter().fold(code.clone(), |s, (old, new)| s.replace(old, new));
            if new != code { fs::write(&file, new)? }
        }
        Ok(())
    }

    /// Copy extensions made when the app was still called RustCanvas (the old folder is left alone)
    fn import_old(&self, old: &Path) -> std::io::Result<()> {
        for d in fs::read_dir(old).into_iter().flatten().flatten() {
            let (from, to) = (d.path(), self.root.join("extensions").join(d.file_name()));
            let Ok(code) = fs::read_to_string(from.join("src/lib.rs")) else { continue };
            // Skip the bundled example unless the user edited it
            if d.file_name() == "rainbow-brush" && code.len() == 738 { continue }
            let toml = fs::read_to_string(from.join("Cargo.toml"))?;
            write(&to.join("src/lib.rs"), code.replace("rustcanvas_sdk", "simple_draw_sdk").as_bytes())?;
            write(&to.join("Cargo.toml"), toml.replace("rustcanvas-sdk", "simple-draw-sdk").as_bytes())?;
            if let Ok(wasm) = fs::read(from.join("extension.wasm")) { write(&to.join("extension.wasm"), &wasm)? }
        }
        Ok(())
    }

    pub fn reload(&mut self) {
        let dirs = fs::read_dir(self.root.join("extensions")).into_iter().flatten().flatten();
        let mut all_fonts = vec![];
        self.list = dirs
            .filter_map(|d| {
                let (dir, fonts) = (d.path(), fonts_in(&d.path().join("fonts")));
                let has_code = dir.join("Cargo.toml").exists();
                if !has_code && fonts.is_empty() { return None }
                all_fonts.extend(fonts);
                Some(Ext {
                    name: d.file_name().to_string_lossy().into(),
                    module: fs::read(dir.join("extension.wasm")).ok().and_then(|b| Module::new(&self.engine, &b).ok()),
                    untrusted: dir.join(UNTRUSTED).exists(),
                    has_code,
                    dir,
                })
            })
            .collect();
        self.list.sort_by(|a, b| a.name.cmp(&b.name));
        all_fonts.sort();
        crate::fonts::set_extension_fonts(all_fonts);
    }

    pub fn find(&self, name: &str) -> Result<usize, String> {
        self.list.iter().position(|e| e.name == name).ok_or(format!("There is no extension called {name}"))
    }

    /// Deletes the extension's folder, code included
    pub fn delete(&mut self, name: &str) -> Result<(), String> {
        let i = self.find(name)?;
        fs::remove_dir_all(&self.list[i].dir).map_err(|e| format!("Could not delete {name}: {e}"))?;
        self.reload();
        Ok(())
    }

    pub fn create(&mut self, name: &str) -> Result<(), String> {
        let ok = name.starts_with(|c: char| c.is_ascii_lowercase())
            && name.chars().all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-');
        if !ok { return Err("Names must start with a lowercase letter and use only a-z, 0-9 and -".into()) }
        let dir = self.root.join("extensions").join(name);
        if dir.exists() { return Err("An extension with that name already exists".into()) }
        let toml = TEMPLATE_TOML.replace("rainbow-brush", name);
        write(&dir.join("Cargo.toml"), toml.as_bytes())
            .and_then(|_| write(&dir.join("src/lib.rs"), TEMPLATE.as_bytes()))
            .map_err(|e| e.to_string())?;
        self.reload();
        Ok(())
    }

    /// What is running in the background, if anything
    pub fn busy(&self) -> Option<&'static str> {
        self.job.as_ref().map(|j| j.0)
    }

    fn start(&mut self, what: &'static str, wake: impl FnOnce() + Send + 'static, work: impl FnOnce() -> Result<String, String> + Send + 'static) {
        let (tx, rx) = mpsc::channel();
        self.job = Some((what, rx));
        std::thread::spawn(move || {
            let _ = tx.send(work());
            wake();
        });
    }

    /// Building runs code from the extension's author, so ask before building an `untrusted` one
    pub fn start_build(&mut self, i: usize, wake: impl FnOnce() + Send + 'static) {
        let (dir, name, target) = (self.list[i].dir.clone(), self.list[i].name.clone(), self.root.join("target"));
        self.start("Building. The first time takes a while", wake, move || {
            let _ = fs::remove_file(dir.join(UNTRUSTED));
            build(&dir, &name, &target).map(|_| format!("{name} is built. Click it in the list to use it"))
        });
    }

    /// `source` is a folder, a .zip, a font file or an https:// link to a git repository
    pub fn start_import(&mut self, source: String, wake: impl FnOnce() + Send + 'static) {
        let all = self.root.join("extensions");
        self.start("Importing", wake, move || import(&source, &all));
    }

    /// Returns the result once a background job has finished
    pub fn poll(&mut self) -> Option<Result<String, String>> {
        let r = match self.job.as_ref()?.1.try_recv() {
            Ok(r) => r,
            Err(mpsc::TryRecvError::Empty) => return None,
            Err(_) => Err("The job stopped unexpectedly".into()),
        };
        self.job = None;
        self.reload();
        Some(r)
    }

    /// Waits for the background job (used by the command line)
    pub fn wait(&mut self) -> Result<String, String> {
        loop {
            if let Some(r) = self.poll() { return r }
            std::thread::sleep(std::time::Duration::from_millis(50));
        }
    }
}

// ───────────── Import ─────────────

const UNTRUSTED: &str = ".untrusted";

fn is_font(p: &Path) -> bool {
    p.extension().and_then(|e| e.to_str()).is_some_and(|e| ["ttf", "otf", "ttc"].contains(&e.to_lowercase().as_str()))
}

fn fonts_in(dir: &Path) -> Vec<PathBuf> {
    fs::read_dir(dir).into_iter().flatten().flatten().map(|d| d.path()).filter(|p| is_font(p)).collect()
}

fn import(source: &str, all: &Path) -> Result<String, String> {
    let source = source.trim();
    let tmp = all.with_file_name(format!("import-{}", std::process::id()));
    let _ = fs::remove_dir_all(&tmp);
    let r = (|| {
        let path = Path::new(source);
        if source.contains("://") {
            let (dir, name) = download(source, &tmp)?;
            return install(&dir, &name, all);
        }
        let name = path.file_stem().unwrap_or_default().to_string_lossy().into_owned();
        if path.is_dir() { return install(path, &name, all) }
        if is_font(path) {
            fs::create_dir_all(&tmp).and_then(|_| fs::copy(path, tmp.join(path.file_name().unwrap()))).map_err(|e| e.to_string())?;
            return install(&tmp, &name, all);
        }
        if path.extension().is_some_and(|e| e.eq_ignore_ascii_case("zip")) {
            let file = fs::File::open(path).map_err(|e| format!("Could not open {source}: {e}"))?;
            zip::ZipArchive::new(file).and_then(|mut z| z.extract(&tmp)).map_err(|e| format!("Could not unzip {source}: {e}"))?;
            return install(&tmp, &name, all);
        }
        Err(format!("{source} is not a folder, .zip, font file or https:// link"))
    })();
    let _ = fs::remove_dir_all(&tmp);
    r
}

/// Gets a git repository. Also accepts GitHub links to a folder: .../tree/<branch>/<folder>
fn download(link: &str, tmp: &Path) -> Result<(PathBuf, String), String> {
    if !link.starts_with("https://") { return Err("Only https:// links are supported".into()) }
    let link = link.split(['?', '#']).next().unwrap().trim_end_matches('/');
    let (repo, rest) = link.split_once("/tree/").unwrap_or((link, ""));
    let (branch, folder) = rest.split_once('/').unwrap_or((rest, ""));
    if folder.split('/').any(|f| f == "..") { return Err("That link is not valid".into()) }
    let mut git = Command::new("git");
    // Never stop to ask for a password: a private or misspelled repository should just fail
    git.env("GIT_TERMINAL_PROMPT", "0").args(["clone", "--quiet", "--depth", "1"]);
    if !branch.is_empty() { git.arg(format!("--branch={branch}")); }
    let out = git.arg("--").arg(repo).arg(tmp).output().map_err(|e| format!("Could not run git. Install it from https://git-scm.com or download the ZIP and import that.\n{e}"))?;
    if !out.status.success() { return Err(format!("Could not download {repo}\n{}", String::from_utf8_lossy(&out.stderr))) }
    let name = if folder.is_empty() { repo } else { folder }.rsplit('/').next().unwrap();
    Ok((tmp.join(folder), name.trim_end_matches(".git").into()))
}

/// Finds every extension inside `from` and copies it in. A folder with only fonts becomes a font pack
fn install(from: &Path, name: &str, all: &Path) -> Result<String, String> {
    let mut found = vec![];
    find_crates(from, 0, &mut found);
    let mut done = vec![];
    if found.is_empty() {
        let fonts: Vec<PathBuf> = fonts_in(from).into_iter().chain(fonts_in(&from.join("fonts"))).collect();
        if fonts.is_empty() {
            return Err("No Simple Draw extension or font was found there.\nAn extension is a Rust project that uses simple-draw-sdk.".into());
        }
        let to = new_dir(all, name)?;
        for f in fonts { copy(&f, &to.join("fonts").join(f.file_name().unwrap())).map_err(|e| e.to_string())? }
        return Ok(format!("Added the fonts in {}. Text uses them automatically", to.file_name().unwrap().to_string_lossy()));
    }
    for (dir, mut toml) in found {
        let crate_name = toml["package"]["name"].as_str().unwrap_or(name).to_string();
        let to = new_dir(all, &crate_name)?;
        let id = to.file_name().unwrap().to_string_lossy().into_owned();
        // Point it at this app's SDK and make sure it builds where we expect
        toml["package"]["name"] = toml_edit::value(id.as_str());
        let mut sdk = toml_edit::InlineTable::new();
        sdk.insert("path", "../../sdk".into());
        toml["dependencies"][SDK] = toml_edit::value(sdk);
        if !toml.contains_key("workspace") { toml["workspace"] = toml_edit::table() }
        if !toml.contains_key("lib") { toml["lib"] = toml_edit::table() }
        toml["lib"]["crate-type"] = toml_edit::value(toml_edit::Array::from_iter(["cdylib"]));
        if let Some(lib) = toml["lib"].as_table_like_mut() { lib.remove("name"); }
        let r = copy(&dir, &to)
            .and_then(|_| write(&to.join("Cargo.toml"), toml.to_string().as_bytes()))
            .and_then(|_| write(&to.join(UNTRUSTED), b""));
        if let Err(e) = r {
            let _ = fs::remove_dir_all(&to);
            return Err(format!("Could not copy {id}: {e}"));
        }
        done.push(if to.join("extension.wasm").exists() { id } else { format!("{id} (click Build to use it)") });
    }
    Ok(format!("Imported {}", done.join(", ")))
}

const SDK: &str = "simple-draw-sdk";

fn find_crates(dir: &Path, depth: u32, out: &mut Vec<(PathBuf, toml_edit::DocumentMut)>) {
    let toml = fs::read_to_string(dir.join("Cargo.toml")).ok().and_then(|t| t.parse::<toml_edit::DocumentMut>().ok());
    if let Some(t) = toml {
        let uses_sdk = t.get("dependencies").and_then(|d| d.get(SDK)).is_some();
        if uses_sdk && t.contains_key("package") && dir.join("src/lib.rs").exists() {
            out.push((dir.into(), t));
            return;
        }
    }
    if depth >= 4 { return }
    let mut dirs: Vec<_> = fs::read_dir(dir).into_iter().flatten().flatten().collect();
    dirs.sort_by_key(|d| d.file_name());
    for d in dirs {
        // file_type does not follow links, so linked folders are skipped
        if d.file_type().is_ok_and(|t| t.is_dir()) && !skip(&d.file_name()) { find_crates(&d.path(), depth + 1, out) }
    }
}

fn skip(name: &std::ffi::OsStr) -> bool {
    [".git", "target", "node_modules", "__MACOSX"].iter().any(|s| name == *s)
}

/// Copies a file or folder, leaving out links and build output
fn copy(from: &Path, to: &Path) -> std::io::Result<()> {
    if from.is_file() {
        fs::create_dir_all(to.parent().unwrap())?;
        return fs::copy(from, to).map(|_| ());
    }
    fs::create_dir_all(to)?;
    for d in fs::read_dir(from)? {
        let d = d?;
        if !d.file_type()?.is_symlink() && !skip(&d.file_name()) { copy(&d.path(), &to.join(d.file_name()))? }
    }
    Ok(())
}

/// Turns any name into a valid extension name and checks that it is free
fn new_dir(all: &Path, name: &str) -> Result<PathBuf, String> {
    let s: String = name.to_lowercase().chars().map(|c| if c.is_ascii_alphanumeric() { c } else { '-' }).collect();
    let s = s.trim_matches(|c: char| c == '-');
    let s = if s.starts_with(|c: char| c.is_ascii_lowercase()) { s.to_string() } else { format!("ext-{s}") };
    let dir = all.join(s.trim_end_matches('-'));
    if dir.exists() {
        return Err(format!("{} is already installed. Delete it first to replace it", dir.file_name().unwrap().to_string_lossy()));
    }
    Ok(dir)
}

fn write(p: &Path, data: &[u8]) -> std::io::Result<()> {
    fs::create_dir_all(p.parent().unwrap())?;
    fs::write(p, data)
}

/// Find tools installed by rustup (they may not be in PATH when the app is started from an icon)
fn tool(name: &str) -> Command {
    let p = dirs::home_dir().unwrap_or_default().join(".cargo/bin").join(format!("{name}{}", std::env::consts::EXE_SUFFIX));
    let mut c = if p.exists() { Command::new(p) } else { Command::new(name) };
    // Do not inherit settings when the app itself was started with `cargo run`
    c.env_remove("RUSTUP_TOOLCHAIN").env_remove("CARGO");
    c
}

fn build(dir: &Path, name: &str, target: &Path) -> Result<(), String> {
    // Install the WebAssembly target the first time. Keep going on failure: it may exist without rustup
    let has = tool("rustup").args(["target", "list", "--installed"]).output();
    if has.is_ok_and(|o| !String::from_utf8_lossy(&o.stdout).contains(TARGET)) {
        let _ = tool("rustup").args(["target", "add", TARGET]).output();
    }
    let out = tool("cargo")
        .args(["build", "--release", "--quiet", "--color", "never", "--target", TARGET, "--target-dir"])
        .arg(target)
        .current_dir(dir)
        .output()
        .map_err(|e| format!("Could not run cargo. Please install Rust from https://rustup.rs\n{e}"))?;
    if !out.status.success() { return Err(String::from_utf8_lossy(&out.stderr).into()) }
    let wasm = target.join(TARGET).join("release").join(format!("{}.wasm", name.replace('-', "_")));
    fs::copy(&wasm, dir.join("extension.wasm")).map_err(|e| format!("{}: {e}", wasm.display()))?;
    Ok(())
}

/// Open with the system's default program
pub fn open(p: &Path) {
    let r = if cfg!(windows) {
        // Works even if no program is associated with .rs
        Command::new(if p.is_dir() { "explorer" } else { "notepad" }).arg(p).spawn()
    } else if cfg!(target_os = "macos") {
        Command::new("open").args(if p.is_dir() { &[][..] } else { &["-t"][..] }).arg(p).spawn()
    } else {
        Command::new("xdg-open").arg(p).spawn()
    };
    if let Err(e) = r { eprintln!("Could not open {}: {e}", p.display()) }
}

#[cfg(test)]
mod tests {
    use super::*;
    use simple_draw_sdk::pt;

    fn temp(n: &str) -> PathBuf {
        let p = std::env::temp_dir().join(format!("rc-test-{n}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&p);
        p
    }
    fn wait(e: &mut Extensions, name: &str) -> Result<String, String> {
        let i = e.find(name).unwrap();
        e.start_build(i, || {});
        e.wait()
    }
    fn import(e: &mut Extensions, s: &str) -> Result<String, String> {
        e.start_import(s.into(), || {});
        e.wait()
    }
    fn input() -> Canvas {
        Canvas { start: Some(pt(0., 0.)), end: Some(pt(90., 50.)), path: vec![pt(0., 0.), pt(50., 20.), pt(90., 50.)], stroke: Some([1, 2, 3, 255]), width: 2.0, ..Default::default() }
    }

    #[test]
    fn bundled_example_runs() {
        let e = Extensions::new(temp("bundled"));
        assert_eq!(e.list[0].run(&input()).unwrap().len(), 2);
    }

    #[test]
    fn imports_extensions_from_the_old_name() {
        let base = temp("import");
        let old = base.join("RustCanvas/extensions/mine");
        write(&old.join("Cargo.toml"), TEMPLATE_TOML.replace("rainbow-brush", "mine").replace("simple-draw-sdk", "rustcanvas-sdk").as_bytes()).unwrap();
        write(&old.join("src/lib.rs"), TEMPLATE.replace("simple_draw_sdk", "rustcanvas_sdk").as_bytes()).unwrap();
        let mut e = Extensions::new(base.join("SimpleDraw"));
        assert_eq!(e.list.len(), 2);
        wait(&mut e, "mine").unwrap();
        assert!(!e.list[0].run(&input()).unwrap().is_empty());
        assert!(old.join("src/lib.rs").exists());
    }

    #[test]
    fn imports_builds_and_deletes() {
        let base = temp("from");
        let repo = base.join("some-repo");
        let toml = "[package]\nname = \"Neon_Brush\"\nversion = \"0.1.0\"\nedition = \"2021\"\n[lib]\nname = \"other\"\ncrate-type = [\"cdylib\"]\n[dependencies]\nsimple-draw-sdk = \"9\"\n";
        write(&repo.join("brushes/neon/Cargo.toml"), toml.as_bytes()).unwrap();
        write(&repo.join("brushes/neon/src/lib.rs"), TEMPLATE.as_bytes()).unwrap();
        write(&repo.join("brushes/neon/target/junk"), b"x").unwrap();
        let mut e = Extensions::new(base.join("SimpleDraw"));
        import(&mut e, repo.to_str().unwrap()).unwrap();
        let i = e.find("neon-brush").unwrap();
        assert!(e.list[i].untrusted && !e.list[i].ready() && !e.list[i].dir.join("target").exists());
        wait(&mut e, "neon-brush").unwrap();
        let i = e.find("neon-brush").unwrap();
        assert!(!e.list[i].untrusted && !e.list[i].run(&input()).unwrap().is_empty());
        assert!(import(&mut e, repo.to_str().unwrap()).unwrap_err().contains("already installed"));
        e.delete("neon-brush").unwrap();
        assert!(e.find("neon-brush").is_err());
        import(&mut e, repo.join("brushes").to_str().unwrap()).unwrap();

        write(&base.join("empty/readme.md"), b"hi").unwrap();
        assert!(import(&mut e, base.join("empty").to_str().unwrap()).unwrap_err().contains("No Simple Draw extension"));
        assert!(import(&mut e, "file:///etc").unwrap_err().contains("https://"));
        let font = base.join("My Font.ttf");
        write(&font, crate::fonts::MAIN).unwrap();
        import(&mut e, font.to_str().unwrap()).unwrap();
        assert!(!e.list[e.find("my-font").unwrap()].has_code);
    }

    #[test]
    fn old_korean_comments_become_english() {
        let root = temp("comments");
        let file = root.join("extensions/mine/src/lib.rs");
        let old = OLD_COMMENTS.iter().map(|c| format!("    {}\n", c.0)).collect::<String>();
        write(&file, (old + "let mine = \"\u{d55c}\u{ae00}\";").as_bytes()).unwrap();
        Extensions::new(root);
        let new = fs::read_to_string(&file).unwrap();
        assert!(OLD_COMMENTS.iter().all(|c| new.contains(c.1) && !new.contains(c.0)));
        assert!(new.contains("let mine = \"\u{d55c}\u{ae00}\";"));
    }

    #[test]
    fn create_build_run_and_survive_bad_code() {
        let mut e = Extensions::new(temp("build"));
        assert!(e.create("../bad-name").is_err());
        e.create("my-star").unwrap();
        wait(&mut e, "my-star").unwrap();
        let find = |e: &Extensions| e.list.iter().position(|x| x.name == "my-star").unwrap();
        assert!(!e.list[find(&e)].run(&input()).unwrap().is_empty());

        let src = e.list[find(&e)].dir.join("src/lib.rs");
        let code = |body: &str| format!("use simple_draw_sdk::*;\nfn draw(c: &mut Canvas) {{ {body} }}\nsimple_draw_sdk::extension!(draw);");
        fs::write(&src, code("let x: i32 = \"a\";")).unwrap();
        assert!(wait(&mut e, "my-star").unwrap_err().contains("mismatched types"));
        for bad in ["let mut n = 0u64; loop { n = std::hint::black_box(n + 1); if n == 0 { c.path.clear() } }", "panic!()", "let mut v = vec![]; loop { v.push(c.path.clone()) }"] {
            fs::write(&src, code(bad)).unwrap();
            wait(&mut e, "my-star").unwrap();
            assert!(e.list[find(&e)].run(&input()).is_err(), "{bad}");
        }
    }
}
