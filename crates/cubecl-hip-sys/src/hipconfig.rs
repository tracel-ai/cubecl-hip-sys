use std::process::Command;

pub const HIPCONFIG: &str = "hipconfig";
pub const HIP_VERSION_OVERRIDE_ENV: &str = "CUBECL_HIP_SYS_HIP_VERSION_OVERRIDE";
pub const HIP_VERSION_DEFAULT_ENV: &str = "CUBECL_HIP_SYS_HIP_VERSION_DEFAULT";

/// Read and validate the HIP patch number stored in environment variable `name` against the manifest at `path`.
///
/// # Assumptions
///
/// When environment variable `name` is set, its value is valid UTF-8 and trims to a patch number
/// declared as a `hip_<patch> = []` feature in the file at `path`.
///
/// # Guarantees
///
/// Returns `Ok(None)` without reading `path` when environment variable `name` is unset. When
/// `name` is set and `path` is readable, returns `Ok(Some(patch))` with surrounding whitespace
/// removed from the variable's value.
///
/// # Panics
///
/// Panics if environment variable `name` is set to non-UTF-8 bytes, or if its trimmed value does
/// not match any `hip_<patch> = []` feature in `path`.
pub fn get_hip_patch_version_from_env<P: AsRef<std::path::Path>>(
    name: &str,
    path: P,
) -> std::io::Result<Option<String>> {
    let value = match std::env::var(name) {
        Ok(value) => value,
        Err(std::env::VarError::NotPresent) => return Ok(None),
        Err(std::env::VarError::NotUnicode(_)) => panic!("{name} is not valid UTF-8"),
    };
    let supported = extract_hip_patches_from_contents(&std::fs::read_to_string(path)?);
    Ok(Some(validate_hip_patch(name, &value, &supported)))
}

fn validate_hip_patch(name: &str, value: &str, supported: &[String]) -> String {
    let patch = value.trim();
    if !supported.iter().any(|candidate| candidate == patch) {
        panic!(
            "{name}='{value}' is not a supported HIP patch number. Supported values: {}",
            supported.join(", ")
        );
    }
    patch.to_owned()
}

/// Query the ROCm installation root via `hipconfig -R`.
///
/// # Assumptions
///
/// When `hipconfig` is present in `PATH`, invoking `hipconfig -R` succeeds without OS execution
/// errors and writes nothing to stderr.
///
/// # Guarantees
///
/// Returns `Err` with [`std::io::ErrorKind::NotFound`] when `hipconfig` is absent from `PATH`.
/// Otherwise returns stdout trimmed of surrounding whitespace with invalid UTF-8 lossily replaced.
///
/// # Panics
///
/// Panics if `hipconfig` fails to spawn with an error other than `NotFound`, or writes any output
/// to stderr.
pub fn get_rocm_path() -> std::io::Result<String> {
    exec_hipconfig(&["-R"])
}

/// Query the HIP installation root via `hipconfig -p`.
///
/// # Assumptions
///
/// When `hipconfig` is present in `PATH`, invoking `hipconfig -p` succeeds without OS execution
/// errors and writes nothing to stderr.
///
/// # Guarantees
///
/// Returns `Err` with [`std::io::ErrorKind::NotFound`] when `hipconfig` is absent from `PATH`.
/// Otherwise returns stdout trimmed of surrounding whitespace with invalid UTF-8 lossily replaced.
///
/// # Panics
///
/// Panics if `hipconfig` fails to spawn with an error other than `NotFound`, or writes any output
/// to stderr.
pub fn get_hip_path() -> std::io::Result<String> {
    exec_hipconfig(&["-p"])
}

/// Parse the HIP patch number from `hipconfig --version` output.
///
/// # Assumptions
///
/// When `hipconfig` is present in `PATH`, invoking `hipconfig --version` succeeds without OS
/// execution errors, writes nothing to stderr, and emits a `<digits>.<digits>.<digits>-` version
/// token on stdout.
///
/// # Guarantees
///
/// Returns `Err` with [`std::io::ErrorKind::NotFound`] when `hipconfig` is absent from `PATH`.
/// Otherwise returns the third numeric group of the leftmost `<digits>.<digits>.<digits>-` match
/// in stdout, preserving any leading zeros.
///
/// # Panics
///
/// Panics if `hipconfig` fails to spawn with an error other than `NotFound`, writes any output to
/// stderr, or produces stdout without a `<digits>.<digits>.<digits>-` substring.
pub fn get_hip_patch_version() -> std::io::Result<String> {
    let hip_version = exec_hipconfig(&["--version"])?;
    Ok(parse_hip_patch_number(&hip_version))
}

/// Build the HIP shared-library directory path from `hipconfig -R`.
///
/// # Assumptions
///
/// When `hipconfig` is present in `PATH`, invoking `hipconfig -R` succeeds without OS execution
/// errors and writes nothing to stderr.
///
/// # Guarantees
///
/// Returns `Err` with [`std::io::ErrorKind::NotFound`] when `hipconfig` is absent from `PATH`.
/// Otherwise appends `/lib` to the trimmed stdout of `hipconfig -R`.
///
/// # Panics
///
/// Panics if `hipconfig` fails to spawn with an error other than `NotFound`, or writes any output
/// to stderr.
pub fn get_hip_ld_library_path() -> std::io::Result<String> {
    let rocm_path = get_rocm_path()?;
    Ok(format!("{rocm_path}/lib"))
}

/// Build the HIP header directory path from `hipconfig -p`.
///
/// # Assumptions
///
/// When `hipconfig` is present in `PATH`, invoking `hipconfig -p` succeeds without OS execution
/// errors and writes nothing to stderr.
///
/// # Guarantees
///
/// Returns `Err` with [`std::io::ErrorKind::NotFound`] when `hipconfig` is absent from `PATH`.
/// Otherwise appends `/include` to the trimmed stdout of `hipconfig -p`.
///
/// # Panics
///
/// Panics if `hipconfig` fails to spawn with an error other than `NotFound`, or writes any output
/// to stderr.
pub fn get_hip_include_path() -> std::io::Result<String> {
    let hip_path = get_hip_path()?;
    Ok(format!("{hip_path}/include"))
}

/// Return the numerically highest `hip_<patch>` feature declared in the manifest at `path`.
///
/// # Assumptions
///
/// The file at `path` is UTF-8 text whose HIP feature lines follow the `hip_<patch> = []` form
/// with `<patch>` fitting in `u32`.
///
/// # Guarantees
///
/// Compares candidate patch numbers numerically rather than lexicographically and preserves the
/// winning feature's original patch digits. Falls back to `"hip_43482"` and prints a
/// `cargo::warning=` line when `path` is readable but declares no `hip_<patch> = []` feature.
pub fn extract_latest_hip_feature_from_path<P: AsRef<std::path::Path>>(
    path: P,
) -> std::io::Result<String> {
    let contents = std::fs::read_to_string(path)?;
    if let Some(feature) = extract_latest_hip_feature_from_contents(&contents) {
        return Ok(feature);
    }
    let feature = "hip_43482";
    println!("cargo::warning=Failed to retrieve the latest feature from 'cubecl-hip-sys' cargo file.\nThis is a bug, open an issue if you can. Fallback to feature '{feature}'.");
    Ok(feature.to_owned())
}

/// Run `hipconfig` with `args`, returning trimmed stdout or `ErrorKind::NotFound` if absent from `PATH`.
///
/// Assumes `hipconfig`, when present in `PATH`, executes without OS errors and writes nothing to stderr.
fn exec_hipconfig(args: &[&str]) -> std::io::Result<String> {
    let output = match Command::new(HIPCONFIG).args(args).output() {
        Ok(output) => output,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
            return Err(missing_hipconfig(error))
        }
        Err(error) => panic!("Failed to run '{HIPCONFIG}' with args '{args:?}', reason: {error}"),
    };
    if !output.stderr.is_empty() {
        panic!(
            "Error executing {HIPCONFIG}. The process returned:\n{}",
            String::from_utf8_lossy(&output.stderr).trim()
        );
    }
    Ok(String::from_utf8_lossy(&output.stdout).trim().to_string())
}

fn missing_hipconfig(error: std::io::Error) -> std::io::Error {
    println!("cargo::warning=Could not find '{HIPCONFIG}' in your PATH. You should install ROCm HIP or ensure '{HIPCONFIG}' is available. For more information please visit https://rocm.docs.amd.com/projects/install-on-linux/en/latest/.");
    error
}

/// Extract every `<patch>` of the `hip_<patch>` features from the given Cargo.toml contents.
fn extract_hip_patches_from_contents(toml: &str) -> Vec<String> {
    // Matches lines like `hip_12345 = []`, capturing the digits.
    toml.lines().filter_map(parse_hip_feature_line).collect()
}

fn parse_hip_feature_line(line: &str) -> Option<String> {
    let after_prefix = line.trim_start().strip_prefix("hip_")?;
    let digit_end = after_prefix
        .find(|character: char| !character.is_ascii_digit())
        .unwrap_or(after_prefix.len());
    let digits = &after_prefix[..digit_end];
    if digits.is_empty() {
        return None;
    }
    let after_eq = after_prefix[digit_end..].trim_start().strip_prefix('=')?;
    let after_open = after_eq.trim_start().strip_prefix('[')?;
    let after_close = after_open.trim_start().strip_prefix(']')?;
    let rest = after_close.trim_start();
    (rest.is_empty() || rest.starts_with('#')).then(|| digits.to_owned())
}

/// Extract the numerically highest `hip_<patch>` feature from `toml`, preserving its patch text.
fn extract_latest_hip_feature_from_contents(toml: &str) -> Option<String> {
    extract_hip_patches_from_contents(toml)
        .into_iter()
        .filter_map(|patch| patch.parse::<u32>().ok().map(|number| (number, patch)))
        .max_by_key(|(number, _)| *number)
        .map(|(_, patch)| format!("hip_{patch}"))
}

/// Extract the HIP patch number from `hipconfig --version` output.
///
/// Assumes `version` contains a `<digits>.<digits>.<digits>-` substring.
fn parse_hip_patch_number(version: &str) -> String {
    if let Some(patch) = extract_patch_before_hyphen(version) {
        return patch.to_owned();
    }
    panic!(
        "Error retrieving HIP patch number from value '{version}': expected '<digits>.<digits>.<digits>-'"
    )
}

/// Find the leftmost `<digits>.<digits>.(<digits>)-` match and return the third group.
fn extract_patch_before_hyphen(version: &str) -> Option<&str> {
    let mut index = 0;
    while index < version.len() {
        match try_match_patch_at(version, index) {
            Ok(patch) => return Some(patch),
            Err(next) => index = next,
        }
    }
    None
}

fn try_match_patch_at(version: &str, start: usize) -> Result<&str, usize> {
    let bytes = version.as_bytes();
    if !bytes.get(start).is_some_and(u8::is_ascii_digit) {
        return Err(start.saturating_add(1));
    }
    let major_end = advance_digits(bytes, start);
    if bytes.get(major_end) != Some(&b'.') {
        return Err(major_end);
    }
    let minor_start = major_end + 1;
    let minor_end = advance_digits(bytes, minor_start);
    if minor_end == minor_start || bytes.get(minor_end) != Some(&b'.') {
        return Err(minor_end);
    }
    let patch_start = minor_end + 1;
    let patch_end = advance_digits(bytes, patch_start);
    if patch_end > patch_start && bytes.get(patch_end) == Some(&b'-') {
        return Ok(&version[patch_start..patch_end]);
    }
    Err(minor_start)
}

fn advance_digits(bytes: &[u8], mut index: usize) -> usize {
    while index < bytes.len() && bytes[index].is_ascii_digit() {
        index += 1;
    }
    index
}

#[cfg(test)]
mod tests {
    use super::*;

    fn supported_patches() -> Vec<String> {
        extract_hip_patches_from_contents("[features]\nhip_52802 = []\nhip_53211 = []\nfoo = []\n")
    }

    #[test]
    fn extract_hip_patches_lists_every_hip_feature() {
        assert_eq!(supported_patches(), ["52802", "53211"]);
    }

    #[test]
    fn override_accepts_supported_patch() {
        assert_eq!(
            validate_hip_patch(HIP_VERSION_OVERRIDE_ENV, "53211", &supported_patches()),
            "53211"
        );
    }

    #[test]
    fn override_trims_surrounding_whitespace() {
        assert_eq!(
            validate_hip_patch(HIP_VERSION_OVERRIDE_ENV, " 52802\n", &supported_patches()),
            "52802"
        );
    }

    #[test]
    #[should_panic(
        expected = "is not a supported HIP patch number. Supported values: 52802, 53211"
    )]
    fn override_rejects_unsupported_patch() {
        validate_hip_patch(HIP_VERSION_OVERRIDE_ENV, "99999", &supported_patches());
    }

    macro_rules! parse_patch_case {
        // Valid input: should not panic, should return Some(expected)
        ($name:ident, $input:expr, Some($expected:expr)) => {
            #[test]
            fn $name() {
                let result = std::panic::catch_unwind(|| parse_hip_patch_number($input));
                let output = result.expect("should not panic for valid version");
                assert_eq!(
                    output, $expected,
                    "parsed patch number should match expected"
                );
            }
        };
        // Invalid input: should panic
        ($name:ident, $input:expr, None) => {
            #[test]
            fn $name() {
                let result = std::panic::catch_unwind(|| parse_hip_patch_number($input));
                assert!(result.is_err(), "should panic for invalid version output");
            }
        };
    }

    parse_patch_case!(parse_patch_standard, "10.20.43482-0f2d60242", Some("43482"));
    parse_patch_case!(parse_patch_leading_zeros, "6.4.00099-test", Some("00099"));
    parse_patch_case!(
        parse_patch_with_prefix,
        "HIP version: 7.14.60850-shim",
        Some("60850")
    );
    parse_patch_case!(
        parse_patch_overlapping_dots,
        "1.2.3.43482-abcdef",
        Some("43482")
    );
    parse_patch_case!(parse_patch_missing_hyphen, "6.4.43482", None);
    parse_patch_case!(parse_patch_missing_minor, "6..43482-test", None);
    parse_patch_case!(parse_patch_missing_patch, "6.4.-test", None);
    parse_patch_case!(parse_patch_completely_invalid, "no numbers", None);

    macro_rules! extract_patches_case {
        ($name:ident, $line:expr, $expected:expr) => {
            #[test]
            fn $name() {
                let expected: &[&str] = &$expected;
                assert_eq!(extract_hip_patches_from_contents($line), expected);
            }
        };
    }

    extract_patches_case!(
        extract_patches_leading_whitespace_compact_eq,
        "  hip_51831=[]",
        ["51831"]
    );
    extract_patches_case!(
        extract_patches_spaces_inside_brackets,
        "hip_52802 = [ ]",
        ["52802"]
    );
    extract_patches_case!(
        extract_patches_trailing_comment,
        "hip_52802 = [] # trailing comment",
        ["52802"]
    );
    extract_patches_case!(extract_patches_ignores_empty_digits, "hip_ = []", []);
    extract_patches_case!(
        extract_patches_ignores_non_empty_list,
        "hip_99999 = [\"other\"]",
        []
    );
    extract_patches_case!(
        extract_patches_ignores_commented_feature,
        "# hip_88888 = []",
        []
    );
    extract_patches_case!(
        extract_patches_ignores_non_digit_suffix,
        "hip_123abc = []",
        []
    );
    extract_patches_case!(
        extract_patches_ignores_trailing_non_comment,
        "hip_52802 = []extra",
        []
    );

    macro_rules! latest_hip_feature_case {
        ($name:ident, $contents:expr, $expected:expr) => {
            #[test]
            fn $name() {
                let got = extract_latest_hip_feature_from_contents($contents);
                assert_eq!(got.as_deref(), $expected);
            }
        };
    }

    latest_hip_feature_case!(
        latest_hip_feature_unordered,
        r#"[features]
hip_42133 = []
hip_43482 = []
hip_42131 = []
hip_42134 = []
hip_41134 = []
default = []
"#,
        Some("hip_43482")
    );

    latest_hip_feature_case!(
        latest_hip_feature_numeric_order,
        r#"[features]
hip_9999 = []
hip_10000 = []
"#,
        Some("hip_10000")
    );

    latest_hip_feature_case!(
        latest_hip_feature_preserves_leading_zeros,
        "[features]\nhip_02000 = []\n",
        Some("hip_02000")
    );

    latest_hip_feature_case!(
        latest_hip_feature_absent,
        r#"[features]
default = []
foo = []
"#,
        None
    );
}
