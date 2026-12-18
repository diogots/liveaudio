use std::env;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    println!("cargo:rerun-if-changed=assets/liveaudio.ico");

    if env::var("CARGO_CFG_TARGET_OS").as_deref() != Ok("windows") {
        return;
    }

    let manifest_dir = PathBuf::from(env::var("CARGO_MANIFEST_DIR").unwrap());
    let out_dir = PathBuf::from(env::var("OUT_DIR").unwrap());
    let ico_path = manifest_dir.join("assets").join("liveaudio.ico");

    if !ico_path.exists() {
        panic!("Icone nao encontrado em {}", ico_path.display());
    }

    let pkg_version = env::var("CARGO_PKG_VERSION").unwrap_or_else(|_| "1.0.0".to_string());
    let (v_major, v_minor, v_patch) = parse_version(&pkg_version);

    // Escape backslashes for Windows .rc string literals.
    let ico_rc_path = ico_path.to_string_lossy().replace('\\', "\\\\");

    let rc_content = format!(
        r#"1 ICON "{ico_rc_path}"

1 VERSIONINFO
FILEVERSION {v_major},{v_minor},{v_patch},0
PRODUCTVERSION {v_major},{v_minor},{v_patch},0
FILEFLAGSMASK 0x3fL
FILEFLAGS 0x0L
FILEOS 0x40004L
FILETYPE 0x1L
FILESUBTYPE 0x0L
BEGIN
    BLOCK "StringFileInfo"
    BEGIN
        BLOCK "040904b0"
        BEGIN
            VALUE "CompanyName", "Diogo Tavares"
            VALUE "FileDescription", "LiveAudio - Player de VS (L = Click | R = VS)"
            VALUE "FileVersion", "{pkg_version}.0"
            VALUE "InternalName", "liveaudio"
            VALUE "OriginalFilename", "liveaudio.exe"
            VALUE "ProductName", "LiveAudio"
            VALUE "ProductVersion", "{pkg_version}"
        END
    END
    BLOCK "VarFileInfo"
    BEGIN
        VALUE "Translation", 0x0409, 1200
    END
END
"#
    );

    let rc_path = out_dir.join("liveaudio.rc");
    let res_path = out_dir.join("liveaudio.res");
    fs::write(&rc_path, rc_content).expect("Falha ao escrever liveaudio.rc");

    let target_env = env::var("CARGO_CFG_TARGET_ENV").unwrap_or_default();
    if target_env == "msvc" {
        let rc_exe = find_rc_exe()
            .expect("Windows SDK rc.exe nao encontrado (verifique o Windows 10/11 SDK)");
        let status = Command::new(&rc_exe)
            .arg("/nologo")
            .arg("/fo")
            .arg(&res_path)
            .arg(&rc_path)
            .status()
            .expect("Falha ao executar rc.exe");
        if !status.success() {
            panic!("rc.exe falhou com codigo {:?}", status.code());
        }
        println!("cargo:rustc-link-arg-bin=liveaudio={}", res_path.display());
    } else {
        // GNU / MinGW fallback using windres -> COFF object
        let obj_path = out_dir.join("liveaudio_res.o");
        let status = Command::new("windres")
            .arg("-i")
            .arg(&rc_path)
            .arg("-O")
            .arg("coff")
            .arg("-o")
            .arg(&obj_path)
            .status()
            .expect("Falha ao executar windres");
        if !status.success() {
            panic!("windres falhou com codigo {:?}", status.code());
        }
        println!("cargo:rustc-link-arg-bin=liveaudio={}", obj_path.display());
    }
}

fn parse_version(ver: &str) -> (u16, u16, u16) {
    let mut parts = ver
        .split(['.', '-'])
        .filter_map(|p| p.parse::<u16>().ok());
    (
        parts.next().unwrap_or(1),
        parts.next().unwrap_or(0),
        parts.next().unwrap_or(0),
    )
}

fn find_rc_exe() -> Option<PathBuf> {
    // 1. Check if rc.exe is directly in PATH
    if Command::new("rc.exe").arg("/?").output().is_ok() {
        return Some(PathBuf::from("rc.exe"));
    }

    // 2. Scan standard Windows Kits 10 / 8.1 directories (newest version first)
    let arch = match env::var("CARGO_CFG_TARGET_ARCH").as_deref() {
        Ok("x86") => "x86",
        Ok("aarch64") => "arm64",
        _ => "x64",
    };

    let program_files_x86 =
        env::var("ProgramFiles(x86)").unwrap_or_else(|_| r"C:\Program Files (x86)".to_string());
    let kits_bin = Path::new(&program_files_x86)
        .join("Windows Kits")
        .join("10")
        .join("bin");

    if let Ok(entries) = fs::read_dir(&kits_bin) {
        let mut versions: Vec<PathBuf> = entries
            .filter_map(|e| e.ok().map(|e| e.path()))
            .filter(|p| p.is_dir())
            .collect();
        versions.sort();
        versions.reverse();

        for ver_dir in versions {
            let candidate = ver_dir.join(arch).join("rc.exe");
            if candidate.exists() {
                return Some(candidate);
            }
        }
    }

    let fallback = kits_bin.join(arch).join("rc.exe");
    if fallback.exists() {
        return Some(fallback);
    }

    None
}
