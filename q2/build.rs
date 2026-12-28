//! Compiles the C parts: faad2, stb_image and q2/c.
use std::path::PathBuf;
use std::process::Command;

fn main() {
    let var = |n: &str| std::env::var(n).unwrap_or_default();
    let (out, root) = (PathBuf::from(var("OUT_DIR")), PathBuf::from(var("CARGO_MANIFEST_DIR")).join(".."));
    let version = std::fs::read_to_string(root.join("VERSION")).expect("VERSION");
    println!("cargo:rustc-env=APP_VERSION={}", version.trim());
    println!("cargo:rerun-if-changed={}", root.join("VERSION").display());
    let q2 = var("CARGO_CFG_TARGET_ARCH") == "mips";
    let faad = root.join("vendor/faad2");
    let mut files: Vec<PathBuf> = std::fs::read_dir(faad.join("libfaad")).unwrap().flatten().map(|e| e.path()).filter(|p| p.extension().is_some_and(|e| e == "c")).collect();
    files.sort();
    for f in ["glue.c", "crash.c", "q2_lang.c"] { files.push(root.join("q2/c").join(f)); }
    println!("cargo:rerun-if-changed={}", root.join("q2/c/q2_lang.h").display());
    // Debian's headers have no list of missing functions for hard-float
    // NaN-2008 (the Q2's kind); nothing here uses such a function.
    std::fs::create_dir_all(out.join("inc/gnu")).unwrap();
    std::fs::write(out.join("inc/gnu/stubs-o32_hard_2008.h"), "").unwrap();
    let mut objects = Vec::new();
    for f in &files {
        let o = out.join(f.file_name().unwrap()).with_extension("o");
        let mut c = Command::new(if q2 { "clang" } else { "cc" });
        if q2 {
            c.args(["--target=mipsel-linux-gnu", "-march=mips32r2", "-mabi=32", "-mfp64", "-mnan=2008", "-mabs=2008"]);
            c.arg("-isystem").arg(out.join("inc"));
            c.arg("-isystem").arg(std::env::var("Q2_HEADERS").unwrap_or_else(|_| "/usr/mipsel-linux-gnu/include".into()));
        }
        c.args(["-O2", "-fPIC", "-w", "-fno-strict-aliasing", "-U_FORTIFY_SOURCE", "-fno-stack-protector"]);
        c.args(["-DSTDC_HEADERS", "-DHAVE_INTTYPES_H=1", "-DHAVE_STDINT_H=1", "-DHAVE_MEMCPY=1", "-DHAVE_STRING_H=1", "-DHAVE_STRINGS_H=1", "-DHAVE_SYS_STAT_H=1", "-DHAVE_SYS_TYPES_H=1", "-DHAVE_LRINTF=1", "-DPACKAGE_VERSION=\"2.11\"", "-DAPPLY_DRC"]);
        c.arg("-I").arg(faad.join("include")).arg("-I").arg(faad.join("libfaad")).arg("-I").arg(root.join("vendor/stb"));
        assert!(c.arg("-c").arg(f).arg("-o").arg(&o).status().expect("a C compiler").success(), "{}", f.display());
        println!("cargo:rerun-if-changed={}", f.display());
        objects.push(o);
    }
    let lib = out.join("libq2c.a");
    let _ = std::fs::remove_file(&lib);
    let ar = if q2 { std::env::var("Q2_AR").unwrap_or_else(|_| "llvm-ar".into()) } else { "ar".into() };
    assert!(Command::new(ar).arg("rcs").arg(&lib).args(&objects).status().expect("ar").success());
    println!("cargo:rustc-link-search=native={}", out.display());
    println!("cargo:rustc-link-lib=static=q2c");
    println!("cargo:rustc-link-lib=dylib=m");
    println!("cargo:rustc-link-lib=dylib=dl");
}
