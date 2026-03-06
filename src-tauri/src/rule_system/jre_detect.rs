use std::path::PathBuf;
use std::process::Command;
use tracing::{debug, info, warn};

pub struct JreInfo {
    pub java_home: PathBuf,
    pub version_major: u32,
}

pub fn detect_jre() -> Option<JreInfo> {
    if let Some(info) = detect_from_java_home() {
        return Some(info);
    }
    detect_from_path()
}

fn detect_from_java_home() -> Option<JreInfo> {
    let java_home = std::env::var("JAVA_HOME").ok()?;
    let path = PathBuf::from(&java_home);
    if !path.exists() {
        debug!(java_home = %java_home, "JAVA_HOME set but path does not exist");
        return None;
    }
    let java_bin = path.join("bin").join("java");
    if !java_bin.exists() {
        debug!("JAVA_HOME/bin/java not found");
        return None;
    }
    let version = check_jre_version(&java_bin)?;
    info!(java_home = %java_home, version = version, "JRE detected via JAVA_HOME");
    Some(JreInfo {
        java_home: path,
        version_major: version,
    })
}

fn detect_from_path() -> Option<JreInfo> {
    let output = Command::new("java")
        .arg("-XshowSettings:property")
        .arg("-version")
        .output()
        .ok()?;

    let stderr = String::from_utf8_lossy(&output.stderr);
    let version = parse_java_version(&stderr)?;

    let java_home = stderr
        .lines()
        .find(|l| l.contains("java.home"))
        .and_then(|l| l.split('=').nth(1))
        .map(|s| PathBuf::from(s.trim()))
        .filter(|p| p.exists())
        .unwrap_or_else(|| {
            which_java().unwrap_or_default()
        });

    if java_home.as_os_str().is_empty() {
        warn!("Found java in PATH but could not determine JAVA_HOME");
        return None;
    }

    info!(java_home = %java_home.display(), version = version, "JRE detected via PATH");
    Some(JreInfo {
        java_home,
        version_major: version,
    })
}

fn which_java() -> Option<PathBuf> {
    Command::new("which")
        .arg("java")
        .output()
        .ok()
        .and_then(|o| {
            let path = String::from_utf8_lossy(&o.stdout).trim().to_string();
            if path.is_empty() {
                return None;
            }
            let pb = PathBuf::from(&path);
            // Resolve symlinks: /usr/bin/java -> /usr/local/opt/openjdk@17/bin/java
            let resolved = std::fs::canonicalize(&pb).unwrap_or(pb);
            // Go up from bin/java to the JDK root
            resolved.parent().and_then(|p| p.parent()).map(PathBuf::from)
        })
}

pub fn check_jre_version(java_bin: &std::path::Path) -> Option<u32> {
    let output = Command::new(java_bin).arg("-version").output().ok()?;
    let stderr = String::from_utf8_lossy(&output.stderr);
    parse_java_version(&stderr)
}

fn parse_java_version(text: &str) -> Option<u32> {
    // Patterns: "openjdk version \"17.0.17\"" or "java version \"1.8.0_292\""
    for line in text.lines() {
        let line = line.trim();
        if !line.contains("version") {
            continue;
        }
        if let Some(start) = line.find('"') {
            if let Some(end) = line[start + 1..].find('"') {
                let ver_str = &line[start + 1..start + 1 + end];
                return parse_version_string(ver_str);
            }
        }
    }
    None
}

fn parse_version_string(ver: &str) -> Option<u32> {
    let parts: Vec<&str> = ver.split('.').collect();
    if parts.is_empty() {
        return None;
    }
    let major: u32 = parts[0].parse().ok()?;
    // Java 8 reports as "1.8.x"
    if major == 1 && parts.len() > 1 {
        return parts[1].parse().ok();
    }
    Some(major)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_parse_java_17() {
        let output = r#"openjdk version "17.0.17" 2025-10-21
OpenJDK Runtime Environment Homebrew (build 17.0.17+0)"#;
        assert_eq!(parse_java_version(output), Some(17));
    }

    #[test]
    fn test_parse_java_8() {
        let output = r#"java version "1.8.0_292"
Java(TM) SE Runtime Environment (build 1.8.0_292-b10)"#;
        assert_eq!(parse_java_version(output), Some(8));
    }

    #[test]
    fn test_parse_java_21() {
        let output = r#"openjdk version "21.0.1" 2023-10-17"#;
        assert_eq!(parse_java_version(output), Some(21));
    }

    #[test]
    fn test_version_string_parsing() {
        assert_eq!(parse_version_string("17.0.17"), Some(17));
        assert_eq!(parse_version_string("1.8.0_292"), Some(8));
        assert_eq!(parse_version_string("21"), Some(21));
    }
}
