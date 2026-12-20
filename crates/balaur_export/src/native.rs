// A game's `.bs` scripts as native code, built with Xcode where it is, else
// clang and lld for any target but an iOS device, beside the game.

use crate::apple::{AppleConfig, IosTemplate, store};
use crate::cache::Cache;
use crate::config::NativeScripts;
use crate::vocabulary::words;
use anyhow::{Context, Result, bail};
use balaur::standalone::{native_scripts_beside, native_scripts_file};
use std::path::{Path, PathBuf};
use std::process::Command;

const AARCH64: &str = "aarch64";
const ARM64: &str = "arm64";
const BIN: &str = "bin";
const CLANG: &str = "clang";
const LLD_LINK: &str = "lld-link";

/// Every build's flags: the C needs no library, and contracting a multiply
/// and an add into one rounding would part its floats from every engine's.
const FLAGS: [&str; 6] = [
    "-O2",
    "-ffreestanding",
    "-fno-math-errno",
    "-fno-stack-protector",
    "-ffp-contract=off",
    "-w",
];

/// Where LLVM installs itself beyond `PATH`: Homebrew keeps lld apart from
/// clang, and Windows has one directory, under whichever Program Files the
/// machine has.
fn known_dirs() -> Vec<PathBuf> {
    let mut dirs: Vec<PathBuf> = [
        "/opt/homebrew/opt/llvm/bin",
        "/opt/homebrew/opt/lld/bin",
        "/usr/local/opt/llvm/bin",
        "/usr/local/opt/lld/bin",
    ]
    .iter()
    .map(PathBuf::from)
    .collect();
    if let Some(programs) = std::env::var_os("ProgramFiles") {
        dirs.push(PathBuf::from(programs).join("LLVM").join(BIN));
    }
    dirs
}

/// The API floor every 64-bit Android ABI shares; the C calls nothing that
/// a later one adds.
const ANDROID_API: u32 = 21;

/// What an export asked of native scripts: their C, built or the export fails.
pub(crate) struct Request {
    pub scripts: balaur::NativeScripts,
    /// `auto`: a desktop or Android export without a compiler leaves the
    /// scripts on the target's engine instead of failing.
    pub auto: bool,
    pub min_macos: String,
    /// Where each file's object is kept, by its C, its target and its compiler.
    pub cache: Option<crate::cache::Cache>,
}

/// The [`Request`] an export makes, or `None` when the scripts stay on the
/// target's engine: `off`, no `.bs` script, or a target that runs no native code.
pub(crate) fn request(
    opts: &crate::Options<'_>,
    config: &crate::ExportConfig,
    extra: &mut [Box<dyn balaur_plugin::Plugin>],
    pack: &balaur::Pack,
    apple: &AppleConfig,
    cache: Option<&crate::cache::Cache>,
) -> Result<Option<Request>> {
    let (mode, project) = (config.native_scripts, opts.path.as_path());
    let wanted = opts
        .target
        .as_deref()
        .is_some_and(|t| crate::split_variant(t).0 != words::targets::WEB);
    if mode == NativeScripts::Off || !wanted {
        return Ok(None);
    }
    let Some(scripts) = balaur::native_scripts(project, extra, pack)? else {
        return Ok(None);
    };
    Ok(Some(Request {
        scripts,
        auto: mode == NativeScripts::Auto,
        min_macos: apple.min_macos.clone(),
        cache: cache.cloned(),
    }))
}

/// clang, and the lld for each object format, each found on its own.
#[derive(Debug, Default)]
pub(crate) struct Llvm {
    clang: Option<PathBuf>,
    ld64: Option<PathBuf>,
    elf: Option<PathBuf>,
    coff: Option<PathBuf>,
}

impl Llvm {
    pub(crate) fn find() -> Self {
        Self::find_in(&search_dirs())
    }

    fn find_in(dirs: &[PathBuf]) -> Self {
        let tool = |name: &str| {
            let file = if cfg!(windows) {
                format!("{name}.exe")
            } else {
                name.to_string()
            };
            dirs.iter().map(|d| d.join(&file)).find(|p| p.is_file())
        };
        Self {
            clang: tool(CLANG),
            ld64: tool("ld64.lld"),
            elf: tool("ld.lld"),
            coff: tool(LLD_LINK),
        }
    }

    /// clang and `linker`, or why the scripts cannot be built here.
    fn with<'a>(
        &'a self,
        linker: Option<&'a Path>,
        name: &str,
    ) -> Result<(&'a Path, &'a Path), String> {
        match (self.clang.as_deref(), linker) {
            (Some(clang), Some(link)) => Ok((clang, link)),
            (None, _) => Err("no clang was found".into()),
            (_, None) => Err(format!("no {name} was found")),
        }
    }
}

/// `BALAUR_LLVM` first, then `PATH`, then where LLVM installs itself, and
/// Debian's `llvm-N` directories newest first.
fn search_dirs() -> Vec<PathBuf> {
    let mut dirs: Vec<PathBuf> = std::env::var_os("BALAUR_LLVM")
        .map(PathBuf::from)
        .into_iter()
        .collect();
    if let Some(path) = std::env::var_os("PATH") {
        dirs.extend(std::env::split_paths(&path));
    }
    dirs.extend(known_dirs());
    let mut versioned: Vec<(u32, PathBuf)> = std::fs::read_dir("/usr/lib")
        .map(|entries| {
            entries
                .flatten()
                .filter_map(|e| {
                    let name = e.file_name().to_string_lossy().into_owned();
                    let version = name.strip_prefix("llvm-")?.parse().ok()?;
                    Some((version, e.path().join(BIN)))
                })
                .collect()
        })
        .unwrap_or_default();
    versioned.sort_by_key(|(version, _)| std::cmp::Reverse(*version));
    dirs.extend(versioned.into_iter().map(|(_, dir)| dir));
    dirs
}

/// Without what a target needs `on` fails, as does any iOS export: scripts
/// left to the device compile at every first launch, or run interpreted on iOS.
fn missing<T>(why: &str) -> Result<T> {
    bail!(
        "the scripts ship as native code, but {why}: install clang and lld, or name their \
         directory in BALAUR_LLVM ([export] native_scripts = \"off\" ships them without)"
    )
}

/// What a desktop or Android export does without a compiler: `on` fails,
/// `auto` ships the scripts for the target's engine to compile, and says so.
fn without(auto: bool, why: &str) -> Result<()> {
    if !auto {
        return missing(why);
    }
    tracing::warn!(
        "{why}, so the scripts ship for the game to compile at every first launch: install \
         clang and lld, or name their directory in BALAUR_LLVM, to ship them as native code"
    );
    Ok(())
}

/// A scratch directory for one build, removed when it goes, holding each of
/// the scripts' C files.
struct Work(PathBuf, Vec<PathBuf>);

impl Work {
    fn new(scripts: &balaur::NativeScripts) -> Result<Self> {
        static NEXT: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
        let n = NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let dir = std::env::temp_dir().join(format!("balaur-native-{}-{n}", std::process::id()));
        std::fs::create_dir_all(&dir).with_context(|| format!("creating {}", dir.display()))?;
        let mut work = Self(dir, Vec::new());
        for (i, c) in scripts.files.iter().enumerate() {
            let source = work.file(&format!("scripts{i}.c"));
            balaur::whole::write_cached(&source, c)
                .with_context(|| format!("writing {}", source.display()))?;
            work.1.push(source);
        }
        Ok(work)
    }

    fn file(&self, name: &str) -> PathBuf {
        self.0.join(name)
    }
}

impl Drop for Work {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn run(cmd: &mut Command, what: &str) -> Result<()> {
    let out = cmd
        .output()
        .with_context(|| format!("{what}: running {}", cmd.get_program().to_string_lossy()))?;
    if !out.status.success() {
        bail!("{what} failed:\n{}", String::from_utf8_lossy(&out.stderr));
    }
    Ok(())
}

/// The C compiler a build runs: LLVM's clang, or Xcode's for an SDK.
enum Cc<'a> {
    Clang(&'a Path),
    Xcode(&'a str),
}

impl Cc<'_> {
    fn command(&self) -> Command {
        match self {
            Cc::Clang(clang) => Command::new(clang),
            Cc::Xcode(sdk) => {
                let mut cmd = Command::new(words::native::XCRUN);
                cmd.args(["--sdk", sdk, CLANG]);
                cmd
            }
        }
    }

    /// What names this compiler in a cache key: its version, and an SDK's.
    fn identity(&self) -> String {
        let said = |cmd: &mut Command| {
            cmd.output()
                .map(|o| String::from_utf8_lossy(&o.stdout).into_owned())
                .unwrap_or_default()
        };
        let mut identity = said(self.command().arg("--version"));
        if let Cc::Xcode(sdk) = self {
            identity.push_str(&said(Command::new(words::native::XCRUN).args([
                "--sdk",
                sdk,
                "--show-sdk-version",
            ])));
        }
        identity
    }
}

/// Each of the scripts' C files compiled for `triple`, as many at once as
/// the machine has cores, or found in the export cache: the objects, in the
/// files' order.
fn compile(cc: &Cc<'_>, work: &Work, triple: &str, cache: Option<&Cache>) -> Result<Vec<PathBuf>> {
    let mut flags: Vec<&str> = FLAGS.to_vec();
    if !triple.contains(words::native::WINDOWS) {
        flags.push("-fPIC");
    }
    let identity = cache.map(|_| cc.identity()).unwrap_or_default();
    let objects: Vec<PathBuf> = (0..work.1.len())
        .map(|i| work.file(&format!("{triple}-{i}.o")))
        .collect();
    // The largest first, so the last to finish is a small one.
    let mut order: Vec<usize> = (0..work.1.len()).collect();
    let size = |i: &usize| std::fs::metadata(&work.1[*i]).map_or(0, |m| m.len());
    order.sort_by_key(|i| std::cmp::Reverse(size(i)));
    let one = |i: usize| -> Result<()> {
        let (source, object) = (&work.1[i], &objects[i]);
        let key = cache
            .map(|_| -> Result<String> {
                let c = std::fs::read(source)?;
                let flags = flags.join(" ");
                Ok(crate::cache::key(&[
                    b"object",
                    identity.as_bytes(),
                    triple.as_bytes(),
                    flags.as_bytes(),
                    &c,
                ]))
            })
            .transpose()?;
        if let (Some(cache), Some(key)) = (cache, &key)
            && let Some(bytes) = cache.get(key)
        {
            return balaur::whole::write_cached(object, bytes)
                .with_context(|| format!("writing {}", object.display()));
        }
        run(
            cc.command()
                .arg("-target")
                .arg(triple)
                .args(&flags)
                .arg("-c")
                .arg("-o")
                .arg(object)
                .arg(source),
            "compiling the scripts' C",
        )?;
        if let (Some(cache), Some(key)) = (cache, &key) {
            cache.put(key, &std::fs::read(object)?);
        }
        Ok(())
    };
    let next = std::sync::atomic::AtomicUsize::new(0);
    let cores = std::thread::available_parallelism().map_or(1, std::num::NonZero::get);
    let failed = std::sync::Mutex::new(None);
    std::thread::scope(|scope| {
        for _ in 0..cores.min(order.len()) {
            scope.spawn(|| {
                while let Some(&i) =
                    order.get(next.fetch_add(1, std::sync::atomic::Ordering::Relaxed))
                {
                    if let Err(err) = one(i) {
                        failed
                            .lock()
                            .unwrap_or_else(std::sync::PoisonError::into_inner)
                            .get_or_insert(err);
                        next.store(order.len(), std::sync::atomic::Ordering::Relaxed);
                    }
                }
            });
        }
    });
    match failed
        .into_inner()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
    {
        Some(err) => Err(err),
        None => Ok(objects),
    }
}

fn link_elf(ld: &Path, objects: &[PathBuf], out: &Path, android: bool) -> Result<()> {
    let mut cmd = Command::new(ld);
    cmd.args(["-shared", "--no-undefined", "-soname"])
        .arg(native_scripts_file(words::native::LINUX));
    // An Android device with 16 KB pages loads nothing aligned to less.
    if android {
        cmd.args(["-z", "max-page-size=16384"]);
    }
    run(cmd.arg("-o").arg(out).args(objects), "linking the scripts")
}

fn link_coff(link: &Path, objects: &[PathBuf], work: &Work, out: &Path, arch: &str) -> Result<()> {
    // lld-link writes an import library beside its output; only the DLL ships.
    let staged = work.file(&format!("{arch}.{}", words::extensions::DLL));
    let machine = if arch == words::targets::X86_64 {
        "x64"
    } else {
        ARM64
    };
    run(
        Command::new(link)
            .args(["/dll", "/noentry", "/nodefaultlib"])
            .arg(format!("/machine:{machine}"))
            .arg(format!("/out:{}", staged.display()))
            .args(objects),
        "linking the scripts",
    )?;
    balaur::whole::copy_cached(&staged, out)
        .with_context(|| format!("writing {}", out.display()))?;
    Ok(())
}

/// One Apple slice: `platform` and `min` as `ld64.lld -platform_version` takes them.
struct AppleSlice<'a> {
    arch: &'a str,
    triple: String,
    sdk: &'a str,
    platform: &'a str,
    min: &'a str,
    /// The SDK lld stamps where no Xcode links, `major.minor`; none stamps
    /// the minimum OS.
    linked: Option<String>,
}

/// The library every Apple one loads: dyld opens none built against a
/// current SDK that loads no other.
const LIBSYSTEM: &str = "/usr/lib/libSystem.B.dylib";

/// `LIBSYSTEM` as lld links it for `slice` where there is no SDK to hold it:
/// a text stub naming no symbol, since the scripts call none.
fn libsystem_stub(work: &Work, slice: &AppleSlice<'_>) -> Result<PathBuf> {
    let target = format!("{}-{}", slice.arch, slice.platform);
    let stub = work.file(&format!("{target}.tbd"));
    let text = format!(
        "--- !tapi-tbd\ntbd-version: 4\ntargets: [ {target} ]\ninstall-name: '{LIBSYSTEM}'\n...\n"
    );
    balaur::whole::write_cached(&stub, text)
        .with_context(|| format!("writing {}", stub.display()))?;
    Ok(stub)
}

fn apple_slice(
    llvm: &Llvm,
    work: &Work,
    slice: &AppleSlice<'_>,
    install: &str,
    out: &Path,
    cache: Option<&Cache>,
) -> Result<Option<String>> {
    if has_xcode(slice.sdk) {
        let cc = Cc::Xcode(slice.sdk);
        let objects = compile(&cc, work, &slice.triple, cache)?;
        run(
            cc.command()
                .args([
                    "-target",
                    &slice.triple,
                    "-dynamiclib",
                    "-install_name",
                    install,
                    "-o",
                ])
                .arg(out)
                .args(&objects),
            "linking the scripts with Xcode",
        )?;
    } else {
        let (clang, ld64) = match llvm.with(llvm.ld64.as_deref(), "ld64.lld") {
            Ok(tools) => tools,
            Err(why) => return Ok(Some(format!("no Xcode here, and {why}"))),
        };
        let objects = compile(&Cc::Clang(clang), work, &slice.triple, cache)?;
        // lld 14 signs a macOS slice of its own accord and an iOS one only when
        // asked, and the simulator loads nothing unsigned. It marks no
        // `__DATA_CONST` read-only either, so the constants stay in `__DATA`.
        run(
            Command::new(ld64)
                .args([
                    "-dylib",
                    "-adhoc_codesign",
                    "-no_data_const",
                    "-arch",
                    slice.arch,
                    "-platform_version",
                    slice.platform,
                    slice.min,
                    slice.linked.as_deref().unwrap_or(slice.min),
                ])
                .args(["-install_name", install, "-o"])
                .arg(out)
                .args(&objects)
                .arg(libsystem_stub(work, slice)?),
            "linking the scripts",
        )?;
    }
    let linked = std::fs::read(out).with_context(|| format!("reading {}", out.display()))?;
    let refused = if !crate::macho::loads(&linked, LIBSYSTEM) {
        Some("loads no libSystem")
    } else if crate::macho::const_data_stays_writable(&linked) {
        Some("keeps its __DATA_CONST writable")
    } else {
        None
    };
    if let Some(why) = refused {
        bail!(
            "the scripts' library for {} {why}, and dyld opens none that does",
            slice.triple
        );
    }
    Ok(None)
}

fn has_xcode(sdk: &str) -> bool {
    cfg!(target_os = "macos")
        && Command::new(words::native::XCRUN)
            .args(["--sdk", sdk, "--show-sdk-path"])
            .output()
            .is_ok_and(|o| o.status.success())
}

/// Thin Mach-O files as one universal file, each slice at a 16 KiB boundary.
fn universal(slices: &[Vec<u8>]) -> Result<Vec<u8>> {
    const ALIGN: u32 = 14;
    let at = |n: usize| n.div_ceil(1 << ALIGN) * (1 << ALIGN);
    let mut out = Vec::new();
    out.extend(0xcafe_babe_u32.to_be_bytes());
    out.extend(u32::try_from(slices.len())?.to_be_bytes());
    let mut offset = at(8 + 20 * slices.len());
    let mut placed = Vec::with_capacity(slices.len());
    for slice in slices {
        let word = |i: usize| {
            slice
                .get(i..i + 4)
                .and_then(|b| b.try_into().ok())
                .map(u32::from_le_bytes)
        };
        if word(0) != Some(MH_MAGIC_64) {
            bail!("a slice that is not a 64-bit Mach-O");
        }
        for w in [
            word(4).unwrap_or_default(),
            word(8).unwrap_or_default(),
            u32::try_from(offset)?,
            u32::try_from(slice.len())?,
            ALIGN,
        ] {
            out.extend(w.to_be_bytes());
        }
        placed.push(offset);
        offset = at(offset + slice.len());
    }
    for (slice, start) in slices.iter().zip(placed) {
        out.resize(start, 0);
        out.extend(slice);
    }
    Ok(out)
}

/// The scripts beside a desktop game's executable, built for `target`: the
/// file written, for a signature to cover, or `None` when it stays on its engine.
pub(crate) fn build_desktop(
    exe: &Path,
    target: &str,
    request: &Request,
) -> Result<Option<PathBuf>> {
    let base = crate::split_variant(target).0;
    let llvm = Llvm::find();
    let work = Work::new(&request.scripts)?;
    let cache = request.cache.as_ref();
    let (os, built) = match base {
        words::targets::LINUX_X64 | words::targets::LINUX_ARM64 => {
            let arch = if base == words::targets::LINUX_X64 {
                words::targets::X86_64
            } else {
                AARCH64
            };
            let (clang, ld) = match llvm.with(llvm.elf.as_deref(), "ld.lld") {
                Ok(tools) => tools,
                Err(why) => return without(request.auto, &why).map(|()| None),
            };
            let cc = Cc::Clang(clang);
            let objects = compile(&cc, &work, &format!("{arch}-linux-gnu"), cache)?;
            let out = native_scripts_beside(exe, words::native::LINUX);
            link_elf(ld, &objects, &out, false)?;
            (words::native::LINUX, out)
        }
        words::targets::WINDOWS_X64 | words::targets::WINDOWS_ARM64 => {
            let arch = if base == words::targets::WINDOWS_X64 {
                words::targets::X86_64
            } else {
                AARCH64
            };
            let (clang, link) = match llvm.with(llvm.coff.as_deref(), LLD_LINK) {
                Ok(tools) => tools,
                Err(why) => return without(request.auto, &why).map(|()| None),
            };
            let cc = Cc::Clang(clang);
            let objects = compile(&cc, &work, &format!("{arch}-pc-windows-msvc"), cache)?;
            let out = native_scripts_beside(exe, words::native::WINDOWS);
            link_coff(link, &objects, &work, &out, arch)?;
            (words::native::WINDOWS, out)
        }
        words::targets::MACOS_UNIVERSAL => {
            let out = native_scripts_beside(exe, words::native::MACOS);
            let install = format!("@rpath/{}", native_scripts_file(words::native::MACOS));
            let mut slices = Vec::new();
            for arch in [ARM64, words::targets::X86_64] {
                let slice = AppleSlice {
                    arch,
                    triple: format!("{arch}-apple-macos{}", request.min_macos),
                    sdk: "macosx",
                    platform: words::native::MACOS,
                    min: &request.min_macos,
                    linked: None,
                };
                let file = work.file(&format!("{arch}.dylib"));
                if let Some(why) = apple_slice(&llvm, &work, &slice, &install, &file, cache)? {
                    return without(request.auto, &why).map(|()| None);
                }
                slices.push(std::fs::read(&file)?);
            }
            if let Some(dir) = out.parent() {
                std::fs::create_dir_all(dir)?;
            }
            balaur::whole::write_cached(&out, universal(&slices)?)
                .with_context(|| format!("writing {}", out.display()))?;
            (words::native::MACOS, out)
        }
        _ => return Ok(None),
    };
    tracing::info!(
        "{} script(s) as native code for {os} -> {}",
        request.scripts.modules,
        built.display()
    );
    Ok(Some(built))
}

/// The scripts in each 64-bit ABI an Android layout carries, as
/// `lib/<abi>/libBalaurScripts.so`; the 32-bit ones keep their engine.
pub(crate) fn build_android(layout: &Path, request: &Request) -> Result<()> {
    let lib = layout.join(words::android::LIB);
    let mut abis: Vec<String> = std::fs::read_dir(&lib)
        .map(|entries| {
            entries
                .flatten()
                .filter(|e| e.path().is_dir())
                .map(|e| e.file_name().to_string_lossy().into_owned())
                .collect()
        })
        .unwrap_or_default();
    abis.sort();
    let llvm = Llvm::find();
    let work = Work::new(&request.scripts)?;
    let cache = request.cache.as_ref();
    for abi in abis {
        let arch = match abi.as_str() {
            words::targets::ARM64_V8A => AARCH64,
            words::targets::X86_64 => words::targets::X86_64,
            other => {
                tracing::info!("{other} has no native scripts; its scripts run on its engine");
                continue;
            }
        };
        let (clang, ld) = match llvm.with(llvm.elf.as_deref(), "ld.lld") {
            Ok(tools) => tools,
            Err(why) => return without(request.auto, &why),
        };
        let triple = format!("{arch}-linux-android{ANDROID_API}");
        let objects = compile(&Cc::Clang(clang), &work, &triple, cache)?;
        let out = lib
            .join(&abi)
            .join(native_scripts_file(words::targets::ANDROID));
        link_elf(ld, &objects, &out, true)?;
        tracing::info!(
            "{} script(s) as native code for {abi} -> {}",
            request.scripts.modules,
            out.display()
        );
    }
    Ok(())
}

/// What a template's executable was built for, read off its Mach-O header.
#[derive(Debug, PartialEq, Eq)]
struct Slice {
    arch: &'static str,
    simulator: bool,
}

const MH_MAGIC_64: u32 = 0xfeed_facf;
const CPU_ARM64: u32 = 0x0100_000c;
const CPU_X86_64: u32 = 0x0100_0007;
const LC_BUILD_VERSION: u32 = 0x32;
const PLATFORM_IOS_SIMULATOR: u32 = 7;

/// Whether the iOS executable `bin` is the simulator's, which the bundle
/// around it has to be built for too.
pub(crate) fn built_for_simulator(bin: &[u8]) -> bool {
    slice_of(bin).is_some_and(|slice| slice.simulator)
}

fn slice_of(bin: &[u8]) -> Option<Slice> {
    let word = |at: usize| Some(u32::from_le_bytes(bin.get(at..at + 4)?.try_into().ok()?));
    if word(0)? != MH_MAGIC_64 {
        return None;
    }
    let arch = match word(4)? {
        CPU_ARM64 => ARM64,
        CPU_X86_64 => words::targets::X86_64,
        _ => return None,
    };
    let mut at = 32;
    for _ in 0..word(16)? {
        let (cmd, size) = (word(at)?, word(at + 4)? as usize);
        if cmd == LC_BUILD_VERSION {
            let simulator = word(at + 8)? == PLATFORM_IOS_SIMULATOR;
            return Some(Slice { arch, simulator });
        }
        at += size;
    }
    Some(Slice {
        arch,
        simulator: false,
    })
}

/// The scripts as `<app>/Frameworks/BalaurScripts.framework`, for the device
/// or the simulator the template's executable was built for.
pub(crate) fn build_framework(
    app: &Path,
    executable: &str,
    request: &Request,
    apple: &AppleConfig,
) -> Result<()> {
    let bin = std::fs::read(app.join(executable))
        .with_context(|| format!("reading the runtime {executable}"))?;
    let Some(slice) = slice_of(&bin) else {
        bail!("{executable} is not an iOS executable this exporter can read");
    };
    let (sdk, platform, plist_platform, suffix) = if slice.simulator {
        (
            store::SIMULATOR_SDK,
            "ios-simulator",
            store::IPHONE_SIMULATOR,
            "-simulator",
        )
    } else {
        (store::DEVICE_SDK, words::targets::IOS, store::IPHONE_OS, "")
    };
    let file = native_scripts_beside(&app.join(executable), words::targets::IOS);
    let dir = file.parent().context("a framework with no directory")?;
    let work = Work::new(&request.scripts)?;
    let staged = work.file("framework");
    let ios = AppleSlice {
        arch: slice.arch,
        triple: format!("{}-apple-ios{}{suffix}", slice.arch, apple.min_ios),
        sdk,
        platform,
        min: &apple.min_ios,
        linked: None,
    };
    let xcode = has_xcode(sdk);
    // Off a Mac, a device's scripts take the SDK and Xcode keys the app's
    // own executable was built with (app_toolchain).
    let (linked, app_keys) = if xcode || slice.simulator {
        None
    } else {
        Some(app_toolchain(app, &bin)?)
    }
    .unzip();
    let ios = AppleSlice { linked, ..ios };
    let install = format!("@rpath/{}", native_scripts_file(words::targets::IOS));
    let cache = request.cache.as_ref();
    if let Some(why) = apple_slice(&Llvm::find(), &work, &ios, &install, &staged, cache)? {
        return missing(&why);
    }
    let toolchain = match (app_keys, xcode) {
        (Some(keys), _) => keys,
        (None, true) => match store::toolchain_here(sdk) {
            Ok(keys) => keys,
            Err(why) => return missing(&format!("{why:#}")),
        },
        (None, false) => Vec::new(),
    };
    let name = balaur::standalone::NATIVE_SCRIPTS;
    let plist = apple.framework_plist(name, plist_platform, &toolchain)?;
    let built = IosTemplate {
        simulator: slice.simulator,
        sdk: crate::macho::sdk(&std::fs::read(&staged)?),
        ..IosTemplate::default()
    };
    store::check(&plist, &built, store::Part::Framework)?;
    std::fs::create_dir_all(dir).with_context(|| format!("creating {}", dir.display()))?;
    balaur::whole::copy_cached(&staged, &file)
        .with_context(|| format!("writing {}", file.display()))?;
    balaur::whole::write_cached(dir.join("Info.plist"), plist)?;
    tracing::info!(
        "{} script(s) as native code for iOS -> {}",
        request.scripts.modules,
        dir.display()
    );
    Ok(())
}

/// The SDK the app's executable `bin` was linked against, `major.minor`,
/// and the Xcode keys its `Info.plist` carries from the template.
fn app_toolchain(app: &Path, bin: &[u8]) -> Result<(String, Vec<(String, String)>)> {
    let plist = app.join("Info.plist");
    let text =
        std::fs::read_to_string(&plist).with_context(|| format!("reading {}", plist.display()))?;
    let keys = IosTemplate::read(&text)?.toolchain;
    match crate::macho::sdk(bin) {
        Some((major, minor)) if (major, minor) != (0, 0) && !keys.is_empty() => {
            Ok((format!("{major}.{minor}"), keys))
        }
        _ => missing(
            "the iOS template names no SDK or Xcode for its scripts to take, and there is no \
             Xcode here: build the template again with scripts/package_runtime.sh",
        ),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn header(cpu: u32, platform: Option<u32>) -> Vec<u8> {
        let mut b = vec![];
        for w in [
            super::MH_MAGIC_64,
            cpu,
            0,
            2,
            u32::from(platform.is_some()),
            24,
            0,
            0,
        ] {
            b.extend(w.to_le_bytes());
        }
        if let Some(p) = platform {
            for w in [super::LC_BUILD_VERSION, 24, p, 0, 0, 0] {
                b.extend(w.to_le_bytes());
            }
        }
        b
    }

    #[test]
    fn a_template_says_whether_it_is_for_the_simulator() {
        assert_eq!(
            slice_of(&header(super::CPU_ARM64, Some(7))),
            Some(Slice {
                arch: "arm64",
                simulator: true
            })
        );
        assert_eq!(
            slice_of(&header(super::CPU_ARM64, Some(2))),
            Some(Slice {
                arch: "arm64",
                simulator: false
            })
        );
        assert_eq!(slice_of(b"#!/bin/sh"), None);
    }

    fn request() -> Request {
        Request {
            scripts: balaur::NativeScripts {
                framework: balaur::standalone::NATIVE_SCRIPTS,
                files: Vec::new(),
                modules: 3,
            },
            auto: false,
            min_macos: "11.0".into(),
            cache: None,
        }
    }

    #[test]
    fn a_universal_file_holds_each_slice_at_its_own_aligned_offset() {
        let a = [header(CPU_ARM64, None), vec![1; 100]].concat();
        let b = [header(CPU_X86_64, None), vec![2; 50]].concat();
        let fat = universal(&[a.clone(), b.clone()]).unwrap();
        let word = |at: usize| u32::from_be_bytes(fat[at..at + 4].try_into().unwrap());
        assert_eq!((word(0), word(4)), (0xcafe_babe, 2));
        for (i, slice) in [&a, &b].into_iter().enumerate() {
            let entry = 8 + 20 * i;
            let (offset, size) = (word(entry + 8) as usize, word(entry + 12) as usize);
            assert_eq!(offset % (1 << 14), 0);
            assert_eq!(&fat[offset..offset + size], slice.as_slice());
        }
        assert_eq!(word(8), CPU_ARM64);
        assert!(universal(&[b"#!/bin/sh".to_vec()]).is_err());
    }

    #[test]
    fn each_tool_is_found_in_whichever_directory_holds_it() {
        let (llvm, lld) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
        let exe = |name: &str| {
            if cfg!(windows) {
                format!("{name}.exe")
            } else {
                name.into()
            }
        };
        std::fs::write(llvm.path().join(exe("clang")), "").unwrap();
        std::fs::write(lld.path().join(exe("ld.lld")), "").unwrap();
        let found = Llvm::find_in(&[llvm.path().into(), lld.path().into()]);
        assert_eq!(found.clang, Some(llvm.path().join(exe("clang"))));
        assert_eq!(found.elf, Some(lld.path().join(exe("ld.lld"))));
        assert!(found.with(found.elf.as_deref(), "ld.lld").is_ok());
        assert_eq!(
            found.with(found.coff.as_deref(), "lld-link").unwrap_err(),
            "no lld-link was found"
        );
    }

    #[test]
    fn without_a_compiler_the_export_fails_naming_the_way_out() {
        let err = missing::<()>("no clang was found").unwrap_err().to_string();
        assert!(err.contains("BALAUR_LLVM"), "{err}");
        assert!(err.contains("native_scripts = \"off\""), "{err}");
    }

    #[test]
    fn auto_without_a_compiler_ships_the_scripts_for_the_engine() {
        assert!(without(true, "no clang was found").is_ok());
        assert!(without(false, "no clang was found").is_err());
    }

    // The real thing, where clang and lld are installed: hello's scripts for
    // each target, each library needing nothing, and this machine's loaded.
    fn hello() -> Request {
        let hello = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples/hello");
        let pack = balaur::build_pack(&hello).unwrap();
        let scripts = balaur::native_scripts(&hello, &mut [], &pack)
            .unwrap()
            .unwrap();
        Request {
            scripts,
            auto: false,
            min_macos: "11.0".into(),
            cache: None,
        }
    }

    /// Whether clang and `linker` are here; when not, it says which is missing.
    fn found(llvm: &Llvm, linker: Option<&Path>, name: &str) -> bool {
        llvm.with(linker, name)
            .map_err(|why| eprintln!("{why}; the native build is not exercised"))
            .is_ok()
    }

    fn magic(path: &Path) -> Vec<u8> {
        std::fs::read(path).unwrap()[..4].to_vec()
    }

    /// `target`'s library beside a game, opening with `start`; loaded when it
    /// is this machine's.
    fn desktop(target: &str, start: &[u8]) {
        let request = hello();
        let out = tempfile::tempdir().unwrap();
        let lib = build_desktop(&out.path().join("game"), target, &request)
            .unwrap()
            .unwrap();
        assert_eq!(magic(&lib)[..start.len()], *start, "{target}");
        let here = match (std::env::consts::OS, std::env::consts::ARCH) {
            ("macos", _) => "macos-universal",
            ("linux", "x86_64") => "linux-x64",
            ("linux", "aarch64") => "linux-arm64-server",
            _ => "",
        };
        if target == here {
            // One entry per distinct unit: a unit given twice is written once.
            assert_eq!(
                balaur::script_bs::load_native(&lib).unwrap(),
                request.scripts.files.len() - 1
            );
        }
    }

    #[test]
    fn linux_x64_builds_hello_needing_nothing() {
        let llvm = Llvm::find();
        if found(&llvm, llvm.elf.as_deref(), "ld.lld") {
            desktop("linux-x64", b"\x7fELF");
        }
    }

    #[test]
    fn linux_arm64_builds_hello_needing_nothing() {
        let llvm = Llvm::find();
        if found(&llvm, llvm.elf.as_deref(), "ld.lld") {
            desktop("linux-arm64-server", b"\x7fELF");
        }
    }

    #[test]
    fn windows_x64_builds_hello_needing_nothing() {
        let llvm = Llvm::find();
        if found(&llvm, llvm.coff.as_deref(), LLD_LINK) {
            desktop("windows-x64", b"MZ");
        }
    }

    #[test]
    fn windows_arm64_builds_hello_needing_nothing() {
        let llvm = Llvm::find();
        if found(&llvm, llvm.coff.as_deref(), LLD_LINK) {
            desktop("windows-arm64", b"MZ");
        }
    }

    #[test]
    fn macos_builds_hello_needing_nothing() {
        let llvm = Llvm::find();
        if has_xcode("macosx") || found(&llvm, llvm.ld64.as_deref(), "ld64.lld") {
            desktop("macos-universal", &[0xca, 0xfe, 0xba, 0xbe]);
        }
    }

    #[test]
    fn the_web_builds_no_native_scripts() {
        let out = tempfile::tempdir().unwrap();
        let built = build_desktop(&out.path().join("game"), "web", &request());
        assert_eq!(built.unwrap(), None);
    }

    #[test]
    fn android_builds_hello_in_each_64_bit_abi() {
        let llvm = Llvm::find();
        if !found(&llvm, llvm.elf.as_deref(), "ld.lld") {
            return;
        }
        let out = tempfile::tempdir().unwrap();
        let layout = out.path().join("android");
        for abi in ["arm64-v8a", "x86_64", "armeabi-v7a"] {
            std::fs::create_dir_all(layout.join("lib").join(abi)).unwrap();
        }
        build_android(&layout, &hello()).unwrap();
        for abi in ["arm64-v8a", "x86_64"] {
            assert_eq!(
                magic(&layout.join("lib").join(abi).join("libBalaurScripts.so")),
                b"\x7fELF"
            );
        }
        assert!(!layout.join("lib/armeabi-v7a/libBalaurScripts.so").exists());
    }

    // With Xcode the framework carries its toolchain's keys; without it
    // they come from the app's template, which must name them.
    #[test]
    fn ios_builds_hello_as_a_framework_with_xcode_or_the_templates_keys() {
        let out = tempfile::tempdir().unwrap();
        let app = out.path().join("Run.app");
        std::fs::create_dir_all(&app).unwrap();
        std::fs::write(app.join("Run"), header(CPU_ARM64, Some(2))).unwrap();
        std::fs::write(app.join("Info.plist"), plist_with(&[])).unwrap();
        let apple = AppleConfig {
            bundle_id: "org.balaur.hello".into(),
            version: "1.0".into(),
            build_number: "1".into(),
            ..AppleConfig::default()
        };
        let built = build_framework(&app, "Run", &hello(), &apple);
        if !has_xcode("iphoneos") {
            let why = format!("{:#}", built.unwrap_err());
            assert!(why.contains("package_runtime.sh"), "{why}");
            return;
        }
        built.unwrap();
        let framework = app.join("Frameworks/BalaurScripts.framework");
        assert_eq!(
            magic(&framework.join("BalaurScripts")),
            MH_MAGIC_64.to_le_bytes()
        );
        let plist = std::fs::read_to_string(framework.join("Info.plist")).unwrap();
        assert!(
            plist.contains("<key>DTPlatformName</key><string>iphoneos</string>"),
            "{plist}"
        );
    }

    // Where there is no Xcode, as in a Linux container: lld links the
    // simulator's slice.
    #[test]
    fn ios_builds_hello_with_lld_where_there_is_no_xcode() {
        let llvm = Llvm::find();
        if !found(&llvm, llvm.ld64.as_deref(), "ld64.lld") {
            return;
        }
        let out = tempfile::tempdir().unwrap();
        let work = Work::new(&hello().scripts).unwrap();
        let simulator = AppleSlice {
            arch: "arm64",
            triple: "arm64-apple-ios15.0-simulator".into(),
            sdk: "no-such-sdk",
            platform: "ios-simulator",
            min: "15.0",
            linked: None,
        };
        let linked = out.path().join("lld-ios");
        assert_eq!(
            apple_slice(&llvm, &work, &simulator, "@rpath/x", &linked, None).unwrap(),
            None
        );
        assert_eq!(
            slice_of(&std::fs::read(&linked).unwrap()),
            Some(Slice {
                arch: "arm64",
                simulator: true
            })
        );
    }

    /// An `Info.plist` holding `keys`, as a template's carries them.
    fn plist_with(keys: &[(&str, &str)]) -> String {
        let body = keys
            .iter()
            .map(|(key, value)| ["<key>", key, "</key><string>", value, "</string>"].concat())
            .collect::<String>();
        format!(
            "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<plist version=\"1.0\"><dict>\
             <key>CFBundleExecutable</key><string>Run</string>{body}</dict></plist>"
        )
    }

    /// A device executable's header that names the SDK it was linked against.
    fn linked_against(major: u32, minor: u32) -> Vec<u8> {
        let mut bin = header(CPU_ARM64, Some(2));
        bin[48..52].copy_from_slice(&(major << 16 | minor << 8).to_le_bytes());
        bin
    }

    // Off a Mac a device's scripts take the SDK the app's executable was
    // linked against and the Xcode keys its template carries; a template
    // naming neither is refused, since lld links against no SDK.
    #[test]
    fn a_devices_scripts_off_a_mac_take_the_apps_sdk_and_xcode() {
        let out = tempfile::tempdir().unwrap();
        let keys = [("DTXcode", "2610"), ("DTPlatformVersion", "26.1")];
        std::fs::write(out.path().join("Info.plist"), plist_with(&keys)).unwrap();
        let (linked, toolchain) = app_toolchain(out.path(), &linked_against(26, 1)).unwrap();
        assert_eq!(linked, "26.1");
        assert_eq!(
            toolchain,
            keys.map(|(key, value)| (key.to_string(), value.to_string()))
        );
        let why = app_toolchain(out.path(), &header(CPU_ARM64, Some(2)))
            .unwrap_err()
            .to_string();
        assert!(why.contains("package_runtime.sh"), "{why}");
        std::fs::write(out.path().join("Info.plist"), plist_with(&[])).unwrap();
        let why = app_toolchain(out.path(), &linked_against(26, 1))
            .unwrap_err()
            .to_string();
        assert!(why.contains("package_runtime.sh"), "{why}");
    }

    // lld links a device's slice with the SDK it is told to stamp.
    #[test]
    fn lld_stamps_a_devices_scripts_with_the_apps_sdk() {
        let llvm = Llvm::find();
        if !found(&llvm, llvm.ld64.as_deref(), "ld64.lld") {
            return;
        }
        let out = tempfile::tempdir().unwrap();
        let work = Work::new(&hello().scripts).unwrap();
        let device = AppleSlice {
            arch: "arm64",
            triple: "arm64-apple-ios15.0".into(),
            sdk: "no-such-sdk",
            platform: "ios",
            min: "15.0",
            linked: Some("26.1".into()),
        };
        let linked = out.path().join("lld-ios-device");
        assert_eq!(
            apple_slice(&llvm, &work, &device, "@rpath/x", &linked, None).unwrap(),
            None
        );
        let bin = std::fs::read(&linked).unwrap();
        assert_eq!(
            slice_of(&bin),
            Some(Slice {
                arch: "arm64",
                simulator: false
            })
        );
        assert_eq!(crate::macho::sdk(&bin), Some((26, 1)));
        assert!(crate::macho::loads(&bin, LIBSYSTEM));
    }

    // dyld refuses a library built against a current SDK that loads no
    // other or keeps its constants writable: this Mac opens lld's.
    #[test]
    fn lld_links_scripts_a_mac_loads_when_stamped_with_a_current_sdk() {
        let llvm = Llvm::find();
        if !found(&llvm, llvm.ld64.as_deref(), "ld64.lld") {
            return;
        }
        let out = tempfile::tempdir().unwrap();
        let request = hello();
        let work = Work::new(&request.scripts).unwrap();
        let arch = if cfg!(target_arch = "aarch64") {
            ARM64
        } else {
            words::targets::X86_64
        };
        let mac = AppleSlice {
            arch,
            triple: format!("{arch}-apple-macos11.0"),
            sdk: "no-such-sdk",
            platform: words::native::MACOS,
            min: "11.0",
            linked: Some("26.1".into()),
        };
        let linked = out.path().join("libBalaurScripts.dylib");
        assert_eq!(
            apple_slice(&llvm, &work, &mac, "@rpath/x", &linked, None).unwrap(),
            None
        );
        if cfg!(target_os = "macos") {
            assert_eq!(
                balaur::script_bs::load_native(&linked).unwrap(),
                request.scripts.files.len() - 1
            );
        }
    }
}
