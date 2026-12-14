use crate::output::OutputFormat;
use std::path::{Path, PathBuf};

/// Optional defaults loaded from a CLI configuration file.
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct FileConfig {
    pub to: Option<String>,
    pub server_name: Option<String>,
    pub ca: Option<PathBuf>,
    pub cert: Option<PathBuf>,
    pub key: Option<PathBuf>,
    pub p12: Option<PathBuf>,
    pub p12_pass: Option<String>,
    pub format: Option<OutputFormat>,
}

impl FileConfig {
    /// Load a flat TOML-style configuration file (`key = "value"`).
    pub fn load(path: &Path) -> Result<Self, String> {
        let content =
            std::fs::read_to_string(path).map_err(|err| format!("{}: {err}", path.display()))?;
        Self::parse(&content).map_err(|err| format!("{}: {err}", path.display()))
    }

    pub fn parse(content: &str) -> Result<Self, String> {
        let mut config = Self::default();
        for (index, raw_line) in content.lines().enumerate() {
            let line_no = index + 1;
            let line = strip_comment(raw_line).trim();
            if line.is_empty() || (line.starts_with('[') && line.ends_with(']')) {
                continue;
            }
            let Some((raw_key, raw_value)) = line.split_once('=') else {
                return Err(format!("line {line_no}: expected `key = value`"));
            };
            let key = raw_key.trim();
            let value = unquote(raw_value.trim())?;
            match key {
                "to" => config.to = Some(value),
                "server_name" | "server-name" => config.server_name = Some(value),
                "ca" => config.ca = Some(PathBuf::from(value)),
                "cert" => config.cert = Some(PathBuf::from(value)),
                "key" => config.key = Some(PathBuf::from(value)),
                "p12" => config.p12 = Some(PathBuf::from(value)),
                "p12_pass" | "p12-pass" => config.p12_pass = Some(value),
                "format" => {
                    config.format = Some(match value.as_str() {
                        "xml" => OutputFormat::Xml,
                        "json" => OutputFormat::Json,
                        "line" => OutputFormat::Line,
                        other => {
                            return Err(format!(
                                "line {line_no}: unsupported format `{other}` (expected xml, json, or line)"
                            ));
                        }
                    });
                }
                other => return Err(format!("line {line_no}: unknown config key `{other}`")),
            }
        }
        Ok(config)
    }
}

fn strip_comment(line: &str) -> &str {
    let mut in_double = false;
    let mut in_single = false;
    for (idx, ch) in line.char_indices() {
        match ch {
            '"' if !in_single => in_double = !in_double,
            '\'' if !in_double => in_single = !in_single,
            '#' if !in_double && !in_single => return &line[..idx],
            _ => {}
        }
    }
    line
}

fn unquote(raw: &str) -> Result<String, String> {
    if raw.len() >= 2 && raw.starts_with('"') && raw.ends_with('"') {
        Ok(raw[1..raw.len() - 1]
            .replace("\\\"", "\"")
            .replace("\\\\", "\\"))
    } else if raw.len() >= 2 && raw.starts_with('\'') && raw.ends_with('\'') {
        Ok(raw[1..raw.len() - 1].to_owned())
    } else if raw.is_empty() {
        Err("empty value".into())
    } else {
        Ok(raw.to_owned())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_valid_config_file() {
        let cfg = FileConfig::parse(
            r#"
            # Default connection
            [connection]
            to = "127.0.0.1:8089"
            ca = "/etc/otak/ca.pem"
            format = "json"
            "#,
        )
        .unwrap();
        assert_eq!(cfg.to.as_deref(), Some("127.0.0.1:8089"));
        assert_eq!(cfg.ca, Some(PathBuf::from("/etc/otak/ca.pem")));
        assert_eq!(cfg.format, Some(OutputFormat::Json));
    }

    #[test]
    fn rejects_unknown_key() {
        let err = FileConfig::parse("bogus = \"1\"").unwrap_err();
        assert!(err.contains("unknown config key"), "{err}");
    }
}
