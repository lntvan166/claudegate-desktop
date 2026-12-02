//! Updating a `.deb` install in place: download the release's `.deb` and its `.sig`, verify the
//! package against the updater's minisign key, and install it with `pkexec apt-get`.
//!
//! The pure parts (version check, URLs, `.sig` parsing and verification, telling a `.deb` install
//! apart, mapping pkexec's exit code, finding the tools) are tested below. Nothing runs as root but
//! `apt-get install` on a file whose bytes were verified, re-read from disk right before pkexec.
//! The version comes from the updater's own check, never from the webview.

use std::ffi::{OsStr, OsString};
use std::io::{BufRead, BufReader, Read};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use base64::Engine;
use minisign_verify::{PublicKey, Signature};

pub const RELEASES: &str = "https://github.com/lntvan166/claudegate-desktop/releases/download";
/// The dpkg package the release's `.deb` installs, and the file listing what it owns.
pub const DPKG_LISTS: &[&str] = &["/var/lib/dpkg/info/claude-gate.list", "/var/lib/dpkg/info/claude-gate:amd64.list"];
pub const DPKG_PACKAGE: &str = "claude-gate";
/// Only amd64 has a `.deb` asset.
pub const DEB_ARCH: &str = "x86_64";

/// Largest `.deb` accepted (the 0.4 package is ~8 MB).
pub const MAX_DEB_BYTES: u64 = 256 * 1024 * 1024;
/// Largest `.sig` accepted (a tauri-signer signature is ~450 bytes).
pub const MAX_SIG_BYTES: u64 = 16 * 1024;

/// `version` when it is strict `MAJOR.MINOR.PATCH`: digits and dots only, no leading zeros. It
/// ends up in a URL and a file name, so anything else is refused.
pub fn valid_version(version: &str) -> Result<&str, String> {
    let bad = || Err(format!("The update's version {version:?} is not a plain MAJOR.MINOR.PATCH version."));
    if version.is_empty() || version.len() > 32 {
        return bad();
    }
    let parts: Vec<&str> = version.split('.').collect();
    if parts.len() != 3 {
        return bad();
    }
    for p in parts {
        if p.is_empty() || !p.bytes().all(|b| b.is_ascii_digit()) || (p.len() > 1 && p.starts_with('0')) {
            return bad();
        }
    }
    Ok(version)
}

/// The release asset's file name for `version` (already validated).
pub fn deb_name(version: &str) -> String {
    format!("ClaudeGate_{version}_amd64.deb")
}

/// The `.deb` and `.sig` URLs for `version` (already validated).
pub fn deb_urls(version: &str) -> (String, String) {
    let deb = format!("{RELEASES}/v{version}/{}", deb_name(version));
    let sig = format!("{deb}.sig");
    (deb, sig)
}

/// Whether dpkg's file list names `exe` (one absolute path per line).
pub fn listed_by_dpkg(exe: &Path, list: &str) -> bool {
    let Some(exe) = exe.to_str() else { return false };
    list.lines().any(|l| l == exe)
}

/// A `.deb` install this app can update: Linux, not an AppImage, amd64, and the running binary
/// (canonical path) is one dpkg's `claude-gate` package owns.
pub fn is_deb_install(linux: bool, appimage: Option<&str>, arch: &str, exe: Option<&Path>, list: Option<&str>) -> bool {
    linux
        && appimage.is_none_or(|p| p.is_empty())
        && arch == DEB_ARCH
        && matches!((exe, list), (Some(e), Some(l)) if listed_by_dpkg(e, l))
}

fn base64_text(what: &str, b64: &str) -> Result<String, String> {
    let bytes = base64::engine::general_purpose::STANDARD
        .decode(b64.trim())
        .map_err(|e| format!("The {what} is not valid base64: {e}"))?;
    String::from_utf8(bytes).map_err(|_| format!("The {what} is not text."))
}

/// Parses a tauri-signer `.sig` file: base64 around a minisign signature (the same format as the
/// AppImage `.sig` and `latest.json`'s `signature`; tauri-plugin-updater decodes it the same way).
pub fn parse_sig(sig_file: &str) -> Result<Signature, String> {
    let text = base64_text("update signature", sig_file)?;
    Signature::decode(&text).map_err(|e| format!("The update signature could not be read: {e}"))
}

fn comment_field<'a>(trusted_comment: &'a str, key: &str) -> Option<&'a str> {
    trusted_comment.split('\t').find_map(|f| f.strip_prefix(key))
}

/// Verifies the `.deb` bytes against the `.sig` file and the updater's public key (base64, as in
/// `tauri.conf.json`). The signature must be good, and its trusted comment (covered by the
/// signature) must name both `version` and this version's `.deb` file, so an older release's
/// genuine package (or another genuine asset) cannot be passed off as the new one.
pub fn verify_deb(data: &[u8], sig_file: &str, pubkey_b64: &str, version: &str) -> Result<(), String> {
    let key_text = base64_text("updater public key", pubkey_b64)?;
    let key = PublicKey::decode(&key_text).map_err(|e| format!("The updater public key could not be read: {e}"))?;
    let sig = parse_sig(sig_file)?;
    key.verify(data, &sig, false)
        .map_err(|_| "The downloaded package does not match its signature. Nothing was installed.".to_string())?;
    let trusted = sig.trusted_comment();
    match comment_field(trusted, "version:") {
        Some(v) if v.trim_start_matches('v') == version => {}
        Some(v) => return Err(format!("The package is signed for version {v}, not {version}. Nothing was installed.")),
        None => return Err("The package signature names no version. Nothing was installed.".into()),
    }
    match comment_field(trusted, "file:") {
        Some(f) if f == deb_name(version) => Ok(()),
        Some(f) => Err(format!("The signature is for {f}, not {}. Nothing was installed.", deb_name(version))),
        None => Err("The package signature names no file. Nothing was installed.".into()),
    }
}

/// The last `n` non-empty lines of `text`.
pub fn tail_lines(text: &str, n: usize) -> String {
    let lines: Vec<&str> = text.lines().map(str::trim_end).filter(|l| !l.trim().is_empty()).collect();
    lines[lines.len().saturating_sub(n)..].join("\n")
}

pub const CANCELLED: &str = "Update cancelled";
pub const CANCELLED_OR_REFUSED: &str = "Update cancelled or not authorized.";

/// What pkexec's exit means. 126: the password dialog was dismissed. 127: not authorised, which
/// is also what a dismissed dialog, a wrong password or a missing polkit agent can give. Both
/// leave the system as it was. Anything else non-zero is apt failing.
pub fn pkexec_result(code: Option<i32>, stderr: &str) -> Result<(), String> {
    match code {
        Some(0) => Ok(()),
        Some(126) => Err(CANCELLED.into()),
        Some(127) => {
            if stderr.contains("authentication agent") {
                Err("Update cancelled or not authorized: no password prompt is available (polkit agent not running).".into())
            } else {
                Err(CANCELLED_OR_REFUSED.into())
            }
        }
        other => {
            let why = match other {
                Some(c) => format!("exit {c}"),
                None => "killed by a signal".into(),
            };
            let tail = tail_lines(stderr, 6);
            if tail.is_empty() {
                Err(format!("Installing the update failed ({why})."))
            } else {
                Err(format!("Installing the update failed ({why}):\n{tail}"))
            }
        }
    }
}

/// The only directories a tool run as root (or trusted to report what root installed) comes from.
pub const SYSTEM_DIRS: &[&str] = &["/usr/bin", "/bin", "/usr/sbin", "/sbin"];

/// `name` from `SYSTEM_DIRS` only, never PATH: the first candidate whose canonical path (`canon`,
/// i.e. `fs::canonicalize`) still sits directly in one of `SYSTEM_DIRS` and passes `ok`
/// (`root_tool`). Returns the canonical path, so a symlink cannot be swapped afterwards.
pub fn pick_root_tool(
    name: &str,
    canon: &dyn Fn(&Path) -> Option<PathBuf>,
    ok: &dyn Fn(&Path) -> bool,
) -> Option<PathBuf> {
    SYSTEM_DIRS.iter().filter_map(|d| canon(&Path::new(d).join(name))).find(|c| {
        c.parent().is_some_and(|p| SYSTEM_DIRS.iter().any(|d| p == Path::new(d))) && ok(c)
    })
}

/// pkexec's argv: apt-get by absolute path, fixed options, the verified file by absolute path.
pub fn pkexec_args(apt_get: &Path, deb: &Path) -> Vec<OsString> {
    vec![
        apt_get.as_os_str().to_owned(),
        "install".into(),
        "-y".into(),
        "--no-remove".into(),
        "--allow-downgrades=no".into(),
        deb.as_os_str().to_owned(),
    ]
}

/// Executable, owned by root and not writable by group or others: fit to run as root.
#[cfg(unix)]
pub fn root_tool(p: &Path) -> bool {
    use std::os::unix::fs::MetadataExt;
    std::fs::metadata(p).is_ok_and(|m| m.is_file() && m.uid() == 0 && m.mode() & 0o022 == 0 && m.mode() & 0o111 != 0)
}

/// Where the private download directory may go, in order: `$XDG_RUNTIME_DIR` (per-user, 0700,
/// tmpfs) when it is an absolute path, then the user's cache dir. Each is checked before use
/// (`update_temp::checked_base`).
pub fn download_bases(runtime_dir: Option<&OsStr>, cache_dir: Option<&Path>) -> Vec<PathBuf> {
    let mut v: Vec<PathBuf> = runtime_dir.map(PathBuf::from).filter(|p| p.is_absolute()).into_iter().collect();
    v.extend(cache_dir.filter(|p| p.is_absolute()).map(|c| c.join("claudegate-desktop")));
    v
}

/// A base directory is fit to hold the package when, by `lstat`, it is a real directory (not a
/// symlink), owned by the user, and not writable by group or others.
pub fn base_ok(is_dir: bool, is_symlink: bool, owner: u32, mode: u32, uid: u32) -> bool {
    is_dir && !is_symlink && owner == uid && mode & 0o022 == 0
}

/// `dpkg-query -W -f='${Version}' claude-gate` printed `out`: is that the version just installed?
pub fn installed_matches(out: &str, version: &str) -> Result<(), String> {
    let got = out.trim();
    if got == version {
        Ok(())
    } else {
        let got = if got.is_empty() { "nothing" } else { got };
        Err(format!("The installed version doesn't match: expected {version}, dpkg reports {got}. The app was not restarted."))
    }
}

/// The `claude-gate` version dpkg has installed, asked unprivileged and without a shell.
pub fn dpkg_version(dpkg_query: &Path) -> Result<String, String> {
    let out = Command::new(dpkg_query)
        .args(["-W", "-f=${Version}", DPKG_PACKAGE])
        .stdin(Stdio::null())
        .output()
        .map_err(|e| format!("Could not run dpkg-query: {e}"))?;
    if !out.status.success() {
        return Err(format!("dpkg-query failed ({}).", out.status));
    }
    Ok(String::from_utf8_lossy(&out.stdout).into_owned())
}

/// `claude-gate`'s dpkg status and version, as `<Status-Abbrev>\t<Version>` (`ii \t0.7.0` for an
/// installed package). Unprivileged, no shell; a non-zero exit (no such package) is an error.
pub fn dpkg_status_version(dpkg_query: &Path) -> Result<String, String> {
    let out = Command::new(dpkg_query)
        .args(["-W", "-f=${db:Status-Abbrev}\t${Version}", DPKG_PACKAGE])
        .stdin(Stdio::null())
        .output()
        .map_err(|e| format!("Could not run dpkg-query: {e}"))?;
    if !out.status.success() {
        return Err(format!("dpkg-query failed ({}).", out.status));
    }
    Ok(String::from_utf8_lossy(&out.stdout).into_owned())
}

/// Runs `pkexec apt-get install …` (no shell, stdin closed) and maps the outcome. `on_started` is
/// called once apt prints its first line, i.e. once the password was accepted.
pub fn run_pkexec(pkexec: &Path, args: &[OsString], on_started: impl FnOnce()) -> Result<(), String> {
    let mut child = Command::new(pkexec)
        .args(args)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|e| format!("Could not start pkexec: {e}"))?;
    let mut stderr = child.stderr.take();
    let err_reader = std::thread::spawn(move || {
        let mut s = String::new();
        if let Some(e) = stderr.as_mut() {
            let _ = e.read_to_string(&mut s);
        }
        s
    });
    let mut on_started = Some(on_started);
    if let Some(out) = child.stdout.take() {
        for _ in BufReader::new(out).lines() {
            if let Some(f) = on_started.take() {
                f();
            }
        }
    }
    let status = child.wait().map_err(|e| format!("pkexec: {e}"))?;
    let err = err_reader.join().unwrap_or_default();
    pkexec_result(status.code(), &err)
}

#[cfg(test)]
mod tests {
    use super::*;

    // A throwaway key pair made for these tests with `tauri signer generate`, and the signature
    // of the 19-byte payload "not a real package\n" made with
    // `tauri signer sign --app-version 9.8.7 ClaudeGate_9.8.7_amd64.deb`. Not the release key.
    const TEST_PUBKEY: &str = "dW50cnVzdGVkIGNvbW1lbnQ6IG1pbmlzaWduIHB1YmxpYyBrZXk6IDBGN0FCNTc4OEYxQjlBNTIKUldSU21odVBlTFY2RDd6SS9vbzdGQy9EejhiZmJ4aEFuQlEwd05aSG1qaEFWS0lycElpWFg3VFUK";
    const TEST_SIG: &str = "dW50cnVzdGVkIGNvbW1lbnQ6IHNpZ25hdHVyZSBmcm9tIHRhdXJpIHNlY3JldCBrZXkKUlVSU21odVBlTFY2RDlWSWt5WnVkUVp0amcvQ09LdG1HNjRYTkFlOEVOb1ZDZU1EOWphQjF5QUVBYXZCS0E2Q1g5cXB0NXBWUmFrZlJVQzd6dHo2Ty9vVmZSUE9XSkhiL2d3PQp0cnVzdGVkIGNvbW1lbnQ6IHRpbWVzdGFtcDoxNzk2MDMxNjE4CWZpbGU6Q2xhdWRlR2F0ZV85LjguN19hbWQ2NC5kZWIJdmVyc2lvbjo5LjguNwpPc2lpTmxEalIxVnRjWGpUZGZtakpHdm5pbmxzTk9VZFVTcGszZnRxek1URjk4SEg0SUt2YTVZWFB0ekxCUjNmTE01YjR2RVcxaDVtbUNJcW5RcW9Edz09Cg==";
    const PAYLOAD: &[u8] = b"not a real package\n";
    // The same key and payload, signed for these tests with trusted comments the tauri signer never
    // writes (it always adds `file:`): one naming no file, one naming the AppImage.
    const TEST_SIG_NO_FILE: &str = "dW50cnVzdGVkIGNvbW1lbnQ6IHNpZ25hdHVyZSBmcm9tIHRhdXJpIHNlY3JldCBrZXkKUlVSU21odVBlTFY2RDU2Z3hwMk9uUE9GOVB5TTM3K3VOWjJQdnUxcVpXaG52dXY2a0Q4TkRaYWN4d1Y5RDZvSUNtR3NHcitCczR1Rml2NVYyT3hCNmcveG0yZ0Jtck41R0FNPQp0cnVzdGVkIGNvbW1lbnQ6IHRpbWVzdGFtcDoxNzk2MDMxNjE4CXZlcnNpb246OS44LjcKbDFBRElDRXRFd3BDY0xKbmNmZkQrZzZGNzZCQmg2cVRrNWN4LzNjSVRFVUNhUWJNeUFzY2xoTG05ZzBacG1mTG80aDNmSEp3RlZFTWpjY2tINGJKQ2c9PQo=";
    const TEST_SIG_APPIMAGE: &str = "dW50cnVzdGVkIGNvbW1lbnQ6IHNpZ25hdHVyZSBmcm9tIHRhdXJpIHNlY3JldCBrZXkKUlVSU21odVBlTFY2RDU2Z3hwMk9uUE9GOVB5TTM3K3VOWjJQdnUxcVpXaG52dXY2a0Q4TkRaYWN4d1Y5RDZvSUNtR3NHcitCczR1Rml2NVYyT3hCNmcveG0yZ0Jtck41R0FNPQp0cnVzdGVkIGNvbW1lbnQ6IHRpbWVzdGFtcDoxNzk2MDMxNjE4CWZpbGU6Q2xhdWRlR2F0ZV85LjguN19hbWQ2NC5BcHBJbWFnZQl2ZXJzaW9uOjkuOC43CnJGWm5LT0NRcUExQlE2LzZqZG16am1kWU13dUYzN0hHdnRsWENrN1NJelAwN1dZcWZBdnNxZTZxZzRLVENTRjNacHFaZDRVM3NwMFVGTVhoUUdSdEJBPT0K";
    // The release key from tauri.conf.json, to prove the real key parses (public only).
    const RELEASE_PUBKEY: &str = "dW50cnVzdGVkIGNvbW1lbnQ6IG1pbmlzaWduIHB1YmxpYyBrZXk6IEM1RTMzREUzMTYyMzEyMDUKUldRRkVpTVc0ejNqeFh0YjVMSVJBazJZZnUwMndJRlpvY2xHcGF6R3kvNlhheSszVHp2QU5KSEQK";
    // The real ClaudeGate_0.4.1_amd64.deb.sig asset (signatures are public).
    const RELEASE_041_SIG: &str = "dW50cnVzdGVkIGNvbW1lbnQ6IHNpZ25hdHVyZSBmcm9tIHRhdXJpIHNlY3JldCBrZXkKUlVRRkVpTVc0ejNqeGRoQnlvLzdZOUhsd2NITkNhdzh4Z0FUdDlLUFRuQzdzUDZJRzRtQm1yZEZtT2hUQTA4UW5LUFJsd2QyRW5kUU5qRVpETHdKRFErODlkSldWeVhKMVE0PQp0cnVzdGVkIGNvbW1lbnQ6IHRpbWVzdGFtcDoxNzk2MDMxMTY0CWZpbGU6Q2xhdWRlR2F0ZV8wLjQuMV9hbWQ2NC5kZWIJdmVyc2lvbjowLjQuMQpoU3JjenBIKytSK3BKcjJ0UkErdmxnaXVQTmJvR3h4OE9SZUdUckpWbVBDZlZVMU5BVmhCbkpsOFRKNmpkSmNQOFpyaWZXQ0cySnNFZGpHZmQvaitBdz09Cg==";

    #[test]
    fn versions_are_strict_semver() {
        for ok in ["0.4.1", "1.0.0", "10.20.30"] {
            assert_eq!(valid_version(ok), Ok(ok));
        }
        for bad in [
            "", "0.4", "0.4.1.2", "v0.4.1", "0.4.1-beta", "0.4.1+b", "01.0.0", "0.04.1", "0..1", "0.4.1/../x", "0.4.1 ",
            "0.4.a", "1.2.3\n", "０.4.1", "0.4.1;rm",
        ] {
            assert!(valid_version(bad).is_err(), "{bad:?} accepted");
        }
        assert!(valid_version(&"1".repeat(40)).is_err());
    }

    #[test]
    fn urls_point_at_the_release_assets() {
        assert_eq!(deb_name("0.4.1"), "ClaudeGate_0.4.1_amd64.deb");
        let (deb, sig) = deb_urls("0.4.1");
        assert_eq!(deb, "https://github.com/lntvan166/claudegate-desktop/releases/download/v0.4.1/ClaudeGate_0.4.1_amd64.deb");
        assert_eq!(sig, format!("{deb}.sig"));
    }

    const LIST: &str = "/usr\n/usr/bin\n/usr/bin/claudegate-desktop\n/usr/bin/claudegate\n/usr/share/applications/ClaudeGate.desktop\n";

    #[test]
    fn a_deb_install_is_the_dpkg_owned_binary_on_amd64_linux() {
        let exe = Path::new("/usr/bin/claudegate-desktop");
        assert!(is_deb_install(true, None, "x86_64", Some(exe), Some(LIST)));
        assert!(is_deb_install(true, Some(""), "x86_64", Some(exe), Some(LIST)));
        // An AppImage, macOS, another arch: not this path.
        assert!(!is_deb_install(true, Some("/home/u/C.AppImage"), "x86_64", Some(exe), Some(LIST)));
        assert!(!is_deb_install(false, None, "x86_64", Some(exe), Some(LIST)));
        assert!(!is_deb_install(true, None, "aarch64", Some(exe), Some(LIST)));
        // A hand-copied binary, a prefix of a listed path, no list, no exe.
        assert!(!is_deb_install(true, None, "x86_64", Some(Path::new("/home/u/bin/claudegate-desktop")), Some(LIST)));
        assert!(!is_deb_install(true, None, "x86_64", Some(Path::new("/usr/bin/claudegate")), Some("/usr/bin/claudegate-desktop\n")));
        assert!(!is_deb_install(true, None, "x86_64", Some(Path::new("/usr/bin")), Some("/usr/bin/claudegate-desktop\n")));
        assert!(!is_deb_install(true, None, "x86_64", Some(exe), None));
        assert!(!is_deb_install(true, None, "x86_64", None, Some(LIST)));
        assert!(!is_deb_install(true, None, "x86_64", Some(exe), Some("")));
    }

    #[test]
    fn a_good_signature_verifies() {
        assert_eq!(verify_deb(PAYLOAD, TEST_SIG, TEST_PUBKEY, "9.8.7"), Ok(()));
        // Trailing whitespace around the .sig file is fine.
        assert_eq!(verify_deb(PAYLOAD, &format!("{TEST_SIG}\n"), TEST_PUBKEY, "9.8.7"), Ok(()));
    }

    #[test]
    fn a_tampered_package_or_wrong_key_is_refused() {
        let mut bad = PAYLOAD.to_vec();
        bad[0] ^= 1;
        assert!(verify_deb(&bad, TEST_SIG, TEST_PUBKEY, "9.8.7").unwrap_err().contains("does not match its signature"));
        assert!(verify_deb(b"", TEST_SIG, TEST_PUBKEY, "9.8.7").is_err());
        // The release key did not sign the test payload.
        assert!(verify_deb(PAYLOAD, TEST_SIG, RELEASE_PUBKEY, "9.8.7").unwrap_err().contains("does not match"));
        // A real release signature does not cover the test payload.
        assert!(verify_deb(PAYLOAD, RELEASE_041_SIG, RELEASE_PUBKEY, "0.4.1").is_err());
    }

    #[test]
    fn the_signed_version_must_be_the_one_installed() {
        let e = verify_deb(PAYLOAD, TEST_SIG, TEST_PUBKEY, "9.8.8").unwrap_err();
        assert!(e.contains("signed for version 9.8.7, not 9.8.8"), "{e}");
    }

    #[test]
    fn the_signature_must_name_this_deb() {
        let e = verify_deb(PAYLOAD, TEST_SIG_NO_FILE, TEST_PUBKEY, "9.8.7").unwrap_err();
        assert_eq!(e, "The package signature names no file. Nothing was installed.");
        let e = verify_deb(PAYLOAD, TEST_SIG_APPIMAGE, TEST_PUBKEY, "9.8.7").unwrap_err();
        assert!(e.contains("is for ClaudeGate_9.8.7_amd64.AppImage, not ClaudeGate_9.8.7_amd64.deb"), "{e}");
    }

    #[test]
    fn malformed_signatures_and_keys_are_refused() {
        assert!(verify_deb(PAYLOAD, "not base64!!", TEST_PUBKEY, "9.8.7").unwrap_err().contains("base64"));
        let junk = base64::engine::general_purpose::STANDARD.encode("hello");
        assert!(verify_deb(PAYLOAD, &junk, TEST_PUBKEY, "9.8.7").unwrap_err().contains("could not be read"));
        assert!(verify_deb(PAYLOAD, TEST_SIG, "", "9.8.7").is_err());
        assert!(verify_deb(PAYLOAD, "", TEST_PUBKEY, "9.8.7").is_err());
    }

    #[test]
    fn the_release_key_and_a_real_deb_sig_parse() {
        let key = base64_text("k", RELEASE_PUBKEY).unwrap();
        assert!(PublicKey::decode(&key).is_ok());
        let sig = parse_sig(RELEASE_041_SIG).unwrap();
        assert_eq!(comment_field(sig.trusted_comment(), "version:"), Some("0.4.1"));
        assert_eq!(comment_field(sig.trusted_comment(), "file:"), Some("ClaudeGate_0.4.1_amd64.deb"));
    }

    /// Verifies a real downloaded release against the real key. Opt-in (no network in tests):
    /// `CLAUDEGATE_REAL_DEB=/path/ClaudeGate_0.4.1_amd64.deb cargo test -- --ignored real_deb`.
    #[test]
    #[ignore]
    fn real_deb_verifies_with_the_release_key() {
        let deb = std::env::var("CLAUDEGATE_REAL_DEB").expect("set CLAUDEGATE_REAL_DEB");
        let version = std::env::var("CLAUDEGATE_REAL_VERSION").unwrap_or_else(|_| "0.4.1".into());
        let data = std::fs::read(&deb).unwrap();
        let sig = std::fs::read_to_string(format!("{deb}.sig")).unwrap();
        assert_eq!(verify_deb(&data, &sig, RELEASE_PUBKEY, &version), Ok(()));
    }

    #[test]
    fn pkexec_exit_codes_map_to_messages() {
        assert_eq!(pkexec_result(Some(0), "anything"), Ok(()));
        assert_eq!(pkexec_result(Some(126), ""), Err(CANCELLED.into()));
        assert_eq!(
            pkexec_result(Some(127), "Error executing command as another user: Not authorized"),
            Err("Update cancelled or not authorized.".into())
        );
        assert!(pkexec_result(Some(127), "Error executing command as another user: No authentication agent found.")
            .unwrap_err()
            .starts_with("Update cancelled or not authorized: no password prompt"));
        let apt = "Reading package lists...\n\nE: Could not get lock /var/lib/dpkg/lock-frontend.\nE: Unable to acquire the dpkg frontend lock\n";
        assert_eq!(
            pkexec_result(Some(100), apt),
            Err("Installing the update failed (exit 100):\nReading package lists...\nE: Could not get lock /var/lib/dpkg/lock-frontend.\nE: Unable to acquire the dpkg frontend lock".into())
        );
        assert_eq!(pkexec_result(Some(1), "  \n"), Err("Installing the update failed (exit 1).".into()));
        assert_eq!(pkexec_result(None, ""), Err("Installing the update failed (killed by a signal).".into()));
    }

    #[test]
    fn tail_keeps_the_last_lines() {
        assert_eq!(tail_lines("a\nb\n\nc\nd\n", 2), "c\nd");
        assert_eq!(tail_lines("a", 5), "a");
        assert_eq!(tail_lines("", 5), "");
    }

    #[test]
    fn root_tools_come_from_fixed_system_dirs_only() {
        let id = |p: &Path| Some(p.to_path_buf());
        let ok = |p: &Path| p == Path::new("/usr/bin/pkexec");
        assert_eq!(pick_root_tool("pkexec", &id, &ok), Some(PathBuf::from("/usr/bin/pkexec")));
        // /bin/apt-get resolving into /usr/bin (merged /usr) is fine: still a system dir.
        let canon = |p: &Path| (p == Path::new("/bin/apt-get")).then(|| PathBuf::from("/usr/bin/apt-get"));
        assert_eq!(pick_root_tool("apt-get", &canon, &|_| true), Some(PathBuf::from("/usr/bin/apt-get")));
        // Nothing found in the system dirs: no fallback to anywhere else.
        assert_eq!(pick_root_tool("pkexec", &|_| None, &|_| true), None);
        // A system-dir symlink pointing out of them is refused.
        let out = |_: &Path| Some(PathBuf::from("/home/u/.local/bin/pkexec"));
        assert_eq!(pick_root_tool("pkexec", &out, &|_| true), None);
        let deeper = |_: &Path| Some(PathBuf::from("/usr/bin/x/pkexec"));
        assert_eq!(pick_root_tool("pkexec", &deeper, &|_| true), None);
        // The check runs on the canonical path.
        let canon = |p: &Path| (p == Path::new("/usr/bin/pkexec")).then(|| PathBuf::from("/usr/sbin/pkexec"));
        let ok = |p: &Path| p == Path::new("/usr/sbin/pkexec");
        assert_eq!(pick_root_tool("pkexec", &canon, &ok), Some(PathBuf::from("/usr/sbin/pkexec")));
        let ok = |p: &Path| p == Path::new("/usr/bin/pkexec");
        assert_eq!(pick_root_tool("pkexec", &canon, &ok), None);
    }

    #[test]
    fn pkexec_runs_apt_get_with_fixed_args_and_the_file() {
        let a = pkexec_args(Path::new("/usr/bin/apt-get"), Path::new("/run/user/1000/claudegate-update-1/ClaudeGate_0.4.2_amd64.deb"));
        let a: Vec<&str> = a.iter().map(|s| s.to_str().unwrap()).collect();
        assert_eq!(
            a,
            ["/usr/bin/apt-get", "install", "-y", "--no-remove", "--allow-downgrades=no", "/run/user/1000/claudegate-update-1/ClaudeGate_0.4.2_amd64.deb"]
        );
    }

    #[test]
    fn downloads_go_to_the_runtime_dir_then_the_cache() {
        let rt = OsStr::new("/run/user/1000");
        let cache = Some(Path::new("/home/u/.cache"));
        assert_eq!(download_bases(Some(rt), cache), [PathBuf::from("/run/user/1000"), PathBuf::from("/home/u/.cache/claudegate-desktop")]);
        assert_eq!(download_bases(Some(OsStr::new("relative")), cache), [PathBuf::from("/home/u/.cache/claudegate-desktop")]);
        assert_eq!(download_bases(None, cache), [PathBuf::from("/home/u/.cache/claudegate-desktop")]);
        assert_eq!(download_bases(Some(rt), None), [PathBuf::from("/run/user/1000")]);
        assert!(download_bases(None, Some(Path::new("rel"))).is_empty());
    }

    #[test]
    fn a_base_dir_must_be_the_users_own_real_unshared_directory() {
        assert!(base_ok(true, false, 1000, 0o40700, 1000));
        assert!(base_ok(true, false, 1000, 0o40755, 1000));
        assert!(!base_ok(true, true, 1000, 0o40700, 1000), "symlink");
        assert!(!base_ok(false, false, 1000, 0o100600, 1000), "a file");
        assert!(!base_ok(true, false, 0, 0o40700, 1000), "owned by root");
        assert!(!base_ok(true, false, 1000, 0o40770, 1000), "group-writable");
        assert!(!base_ok(true, false, 1000, 0o41777, 1000), "world-writable /tmp style");
    }

    #[test]
    fn the_installed_version_must_be_the_one_installed() {
        assert_eq!(installed_matches("0.4.2", "0.4.2"), Ok(()));
        assert_eq!(installed_matches("0.4.2\n", "0.4.2"), Ok(()));
        let e = installed_matches("0.4.1", "0.4.2").unwrap_err();
        assert!(e.starts_with("The installed version doesn't match: expected 0.4.2, dpkg reports 0.4.1"), "{e}");
        assert!(installed_matches("", "0.4.2").unwrap_err().contains("dpkg reports nothing"));
        assert!(installed_matches("0.4.2-1", "0.4.2").is_err());
    }

    #[cfg(unix)]
    #[test]
    fn run_pkexec_maps_a_stand_in_program() {
        // `sh` stands in for pkexec: no root, no apt. Exit 126 is a cancel; stdout marks the start.
        let started = std::cell::Cell::new(false);
        let args: Vec<OsString> = vec!["-c".into(), "echo hi; echo 'E: broken' >&2; exit 100".into()];
        let r = run_pkexec(Path::new("/bin/sh"), &args, || started.set(true));
        assert_eq!(r, Err("Installing the update failed (exit 100):\nE: broken".into()));
        assert!(started.get());
        let started = std::cell::Cell::new(false);
        let args: Vec<OsString> = vec!["-c".into(), "exit 126".into()];
        assert_eq!(run_pkexec(Path::new("/bin/sh"), &args, || started.set(true)), Err(CANCELLED.into()));
        assert!(!started.get());
    }
}
