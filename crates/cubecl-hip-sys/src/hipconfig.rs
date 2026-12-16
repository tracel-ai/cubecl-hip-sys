use std::process::Command;

pub const HIPCONFIG: &str = "hipconfig";
pub const HIP_VERSION_OVERRIDE_ENV: &str = "CUBECL_HIP_SYS_HIP_VERSION_OVERRIDE";
pub const HIP_VERSION_DEFAULT_ENV: &str = "CUBECL_HIP_SYS_HIP_VERSION_DEFAULT";

/// Read the HIP patch number held by the environment variable `name`, if set.
/// Panics if the value is not one of the `hip_<patch>` features declared in the cargo file at `path`.
pub fn get_hip_patch_version_from_env<P: AsRef<std::path::Path>>(
    name: &str,
    path: P,
) -> std::io::Result<Option<String>> {
    let Ok(value) = std::env::var(name) else {
        return Ok(None);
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

/// Retrieve the ROCM_PATH with `hipconfig -R` command.
pub fn get_rocm_path() -> std::io::Result<String> {
    exec_hipconfig(&["-R"])
}

/// Retrieve the HIP_PATH with `hipconfig -p` command.
pub fn get_hip_path() -> std::io::Result<String> {
    exec_hipconfig(&["-p"])
}

/// Retrieve the HIP patch number from the `hipconfig --version` output
pub fn get_hip_patch_version() -> std::io::Result<String> {
    let hip_version = exec_hipconfig(&["--version"])?;
    parse_hip_patch_number(&hip_version)
}

/// Return the HIP path suitable for LD_LIBRARY_PATH.
pub fn get_hip_ld_library_path() -> std::io::Result<String> {
    let rocm_path = get_rocm_path()?;
    Ok(format!("{rocm_path}/lib"))
}

/// Return the include path for HIP
pub fn get_hip_include_path() -> std::io::Result<String> {
    let hip_path = get_hip_path()?;
    Ok(format!("{hip_path}/include"))
}

/// Read the file at `path`, then return the latest `hip_<patch>` feature if any.
pub fn extract_latest_hip_feature_from_path<P: AsRef<std::path::Path>>(
    path: P,
) -> std::io::Result<String> {
    let s = std::fs::read_to_string(path)?;
    match extract_latest_hip_feature_from_contents(&s) {
        Some(feature) => Ok(feature),
        None => {
            let feature = "hip_43482";
            println!("cargo::warning=Failed to retrieve the latest feature from 'cubecl-hip-sys' cargo file.\nThis is a bug, open an issue if you can. Fallback to feature '{feature}'.");
            Ok(feature.to_owned())
        }
    }
}

/// Execute hipconfig
fn exec_hipconfig(args: &[&str]) -> std::io::Result<String> {
    match Command::new(HIPCONFIG).args(args).output() {
        Ok(output) => {
            if output.stderr.is_empty() {
                Ok(String::from_utf8_lossy(&output.stdout).trim().to_string())
            } else {
                panic!(
                    "Error executing {HIPCONFIG}. The process returned:\n{}",
                    String::from_utf8_lossy(&output.stderr).trim()
                );
            }
        }
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
            println!("cargo::warning=Could not find '{HIPCONFIG}' in your PATH. You should install ROCm HIP or ensure '{HIPCONFIG}' is available. For more information please visit https://rocm.docs.amd.com/projects/install-on-linux/en/latest/.");
            Err(e)
        }
        Err(e) => panic!(
            "Failed to run '{HIPCONFIG}' with args '{args:?}', reason: {}",
            e
        ),
    }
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
    after_eq
        .trim_start()
        .starts_with("[]")
        .then(|| digits.to_owned())
}

/// Extract the latest `hip_<patch>` feature from the given Cargo.toml contents.
/// Return `Some("hip_<max_patch>")` or `None` if no such feature is found.
fn extract_latest_hip_feature_from_contents(toml: &str) -> Option<String> {
    extract_hip_patches_from_contents(toml)
        .iter()
        .filter_map(|patch| patch.parse::<u32>().ok())
        .max()
        .map(|patch| format!("hip_{patch}"))
}

/// Extract the HIP patch number from hipconfig version output.
fn parse_hip_patch_number(version: &str) -> std::io::Result<String> {
    if let Some(patch) = extract_patch_before_hyphen(version) {
        return Ok(patch.to_owned());
    }
    // cannot parse for the patch number
    panic!("Error retrieving HIP patch number from value '{version}'")
}

/// Find the leftmost `<digits>.<digits>.(<digits>)-` match and return the third group.
fn extract_patch_before_hyphen(version: &str) -> Option<&str> {
    let bytes = version.as_bytes();
    let mut index = 0;
    while index < bytes.len() {
        if !bytes[index].is_ascii_digit() {
            index += 1;
            continue;
        }
        let major_end = advance_digits(bytes, index);
        if bytes.get(major_end) != Some(&b'.') {
            index = major_end;
            continue;
        }
        let minor_start = major_end + 1;
        let minor_end = advance_digits(bytes, minor_start);
        if minor_end == minor_start || bytes.get(minor_end) != Some(&b'.') {
            index = minor_end;
            continue;
        }
        let patch_start = minor_end + 1;
        let patch_end = advance_digits(bytes, patch_start);
        if patch_end > patch_start && bytes.get(patch_end) == Some(&b'-') {
            return Some(&version[patch_start..patch_end]);
        }
        index = minor_start;
    }
    None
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
    #[should_panic(expected = "Supported values: 52802, 53211")]
    fn override_rejects_unknown_patch() {
        validate_hip_patch(HIP_VERSION_OVERRIDE_ENV, "99999", &supported_patches());
    }

    #[test]
    #[should_panic(expected = "not a supported HIP patch number")]
    fn override_rejects_non_numeric_value() {
        validate_hip_patch(HIP_VERSION_OVERRIDE_ENV, "7.2.4", &supported_patches());
    }

    macro_rules! parse_patch_case {
        // Valid input: should not panic, should return Some(expected)
        ($name:ident, $input:expr, Some($expected:expr)) => {
            #[test]
            fn $name() {
                let result = std::panic::catch_unwind(|| parse_hip_patch_number($input));
                let output = result.expect("should not panic for valid version");
                assert_eq!(
                    output.unwrap(),
                    $expected,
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

    parse_patch_case!(parse_patch_standard, "6.4.43482-0f2d60242", Some("43482"));
    parse_patch_case!(parse_patch_with_rc_suffix, "10.20.54321-rc1", Some("54321"));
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

    #[test]
    fn extract_hip_patches_handles_whitespace_and_ignores_non_empty_lists() {
        let toml = "\
[features]
  hip_51831=[]
hip_52802 = [] # trailing comment
hip_ = []
hip_99999 = [\"other\"]
# hip_88888 = []
hip_123abc = []
";
        assert_eq!(extract_hip_patches_from_contents(toml), ["51831", "52802"]);
    }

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
        latest_hip_feature_standard,
        r#"[features]
default = []
hip_41134 = []
hip_42131 = []
hip_42133 = []
hip_42134 = []
hip_43482 = []
"#,
        Some("hip_43482")
    );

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
        latest_hip_feature_with_comments,
        r#"[features]
# Supported HIP patch versions
hip_10000 = []
# legacy
hip_02000 = []
"#,
        Some("hip_10000")
    );

    latest_hip_feature_case!(
        latest_hip_feature_no_hip_features,
        r#"[features]
default = []
foo = []
bar = []
"#,
        None
    );

    latest_hip_feature_case!(
        latest_hip_feature_no_features_section,
        r#"workspace = true
name = "example"
version = "0.1.0"
"#,
        None
    );
}
