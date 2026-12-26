//! Compiles the C++ test programs: one with ENABLE_TIMESAVER, one without.

use std::env;
use std::path::{Path, PathBuf};
use std::process::Command;

fn main() {
    let root = PathBuf::from(env::var_os("CARGO_MANIFEST_DIR").expect("set by cargo"));
    let header_dir = root.join("../../cpp");
    let out = PathBuf::from(env::var_os("OUT_DIR").expect("set by cargo"));
    for file in [
        "cpp/tests.cpp",
        "cpp/disabled.cpp",
        "../../cpp/trace_client.hpp",
    ] {
        println!("cargo::rerun-if-changed={}", root.join(file).display());
    }
    let tests = compile(
        &root.join("cpp/tests.cpp"),
        &header_dir,
        &out,
        "cpp_tests",
        "c++17",
        true,
    );
    let disabled = compile(
        &root.join("cpp/disabled.cpp"),
        &header_dir,
        &out,
        "cpp_disabled",
        "c++17",
        false,
    );
    // Only that it compiles without warnings: engines use newer standards too.
    compile(
        &root.join("cpp/tests.cpp"),
        &header_dir,
        &out,
        "cpp_tests_20",
        "c++20",
        true,
    );
    println!("cargo::rustc-env=TRACE_CPP_TESTS={}", tests.display());
    println!("cargo::rustc-env=TRACE_CPP_DISABLED={}", disabled.display());
}

fn compile(
    source: &Path,
    include: &Path,
    out: &Path,
    name: &str,
    standard: &str,
    enabled: bool,
) -> PathBuf {
    let compiler = cc::Build::new().cpp(true).warnings(false).get_compiler();
    let exe = out.join(if cfg!(windows) {
        format!("{name}.exe")
    } else {
        name.to_owned()
    });
    let mut command: Command = compiler.to_command();
    if compiler.is_like_msvc() {
        command.args(["/nologo", "/EHsc", "/W4", "/WX", "/O2", "/permissive-"]);
        command.arg(format!("/std:{standard}"));
        command.arg(format!("/I{}", include.display()));
        if enabled {
            command.arg("/DENABLE_TIMESAVER");
        }
        command.arg(source);
        command.arg(format!("/Fe:{}", exe.display()));
        command.arg(format!(
            "/Fo:{}",
            out.join(name).with_extension("obj").display()
        ));
    } else {
        command.args([
            "-O2",
            "-Wall",
            "-Wextra",
            "-Wpedantic",
            "-Wshadow",
            "-Wconversion",
            "-Werror",
            "-pthread",
        ]);
        command.arg(format!("-std={standard}"));
        command.arg("-I").arg(include);
        if enabled {
            command.arg("-DENABLE_TIMESAVER");
        }
        command.arg(source).arg("-o").arg(&exe);
        if env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("windows") {
            command.arg("-lws2_32");
        }
    }
    let output = command
        .output()
        .unwrap_or_else(|error| panic!("the C++ compiler could not be started: {error}"));
    assert!(
        output.status.success(),
        "compiling {} failed:\n{}{}",
        source.display(),
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
    exe
}
