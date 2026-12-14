//! Workspace packaging tasks invoked via `cargo xtask dist <format>`.

use std::env;
use std::path::PathBuf;
use std::process::{Command, ExitCode};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum DistFormat {
    Tarball,
    Deb,
    Rpm,
    AppImage,
    Oci,
}

impl DistFormat {
    fn parse(raw: &str) -> Result<Self, String> {
        match raw {
            "tarball" | "tgz" => Ok(Self::Tarball),
            "deb" => Ok(Self::Deb),
            "rpm" => Ok(Self::Rpm),
            "appimage" => Ok(Self::AppImage),
            "oci" | "docker" => Ok(Self::Oci),
            other => Err(format!(
                "unknown dist format `{other}` (expected tarball, deb, rpm, appimage, or oci)"
            )),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct Step {
    program: String,
    args: Vec<String>,
}

impl Step {
    fn new(program: &str, args: &[&str]) -> Self {
        Self {
            program: program.to_owned(),
            args: args.iter().map(|arg| (*arg).to_owned()).collect(),
        }
    }

    fn display(&self) -> String {
        if self.args.is_empty() {
            self.program.clone()
        } else {
            format!("{} {}", self.program, self.args.join(" "))
        }
    }
}

fn usage() -> &'static str {
    "Usage: cargo xtask dist <format> [--dry-run]\n\nFormats:\n  tarball   Build release CLI archive in target/dist/\n  deb       Build Debian package via cargo-deb\n  rpm       Build RPM package via cargo-generate-rpm\n  appimage  Build AppImage via linuxdeploy\n  oci       Build static musl OCI image ghcr.io/openhatos/otak"
}

fn plan(format: DistFormat) -> Vec<Step> {
    match format {
        DistFormat::Tarball => vec![
            Step::new(
                "cargo",
                &["build", "--locked", "--release", "-p", "otak-cli"],
            ),
            Step::new(
                "sh",
                &[
                    "-c",
                    "mkdir -p target/dist && tar -czf target/dist/otak-cli.tgz -C target/release otak",
                ],
            ),
        ],
        DistFormat::Deb => vec![Step::new(
            "cargo",
            &[
                "deb",
                "--locked",
                "-p",
                "otak-cli",
                "--output",
                "target/dist",
            ],
        )],
        DistFormat::Rpm => vec![
            Step::new(
                "cargo",
                &["build", "--locked", "--release", "-p", "otak-cli"],
            ),
            Step::new(
                "cargo",
                &["generate-rpm", "-p", "apps/otak-cli", "-o", "target/dist"],
            ),
        ],
        DistFormat::AppImage => vec![
            Step::new(
                "cargo",
                &["build", "--locked", "--release", "-p", "otak-cli"],
            ),
            Step::new(
                "linuxdeploy",
                &[
                    "--appdir",
                    "target/dist/otak.AppDir",
                    "--executable",
                    "target/release/otak",
                    "--desktop-file",
                    "packaging/linux/otak.desktop",
                    "--icon-file",
                    "packaging/linux/otak.svg",
                    "--output",
                    "appimage",
                ],
            ),
        ],
        DistFormat::Oci => vec![Step::new(
            "docker",
            &[
                "build",
                "-f",
                "packaging/oci/Dockerfile.otak",
                "-t",
                "ghcr.io/openhatos/otak:local",
                ".",
            ],
        )],
    }
}

fn workspace_root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .expect("xtask lives under workspace root")
        .to_path_buf()
}

fn run_args(args: &[String]) -> Result<(), String> {
    if args.is_empty() || matches!(args[0].as_str(), "-h" | "--help" | "help") {
        println!("{}", usage());
        return Ok(());
    }
    if args[0] != "dist" {
        return Err(format!("unknown subcommand `{}`\n\n{}", args[0], usage()));
    }
    let Some(format_arg) = args.get(1) else {
        return Err(format!("missing dist format\n\n{}", usage()));
    };
    if matches!(format_arg.as_str(), "-h" | "--help") {
        println!("{}", usage());
        return Ok(());
    }
    let format = DistFormat::parse(format_arg)?;
    let dry_run = args[2..].iter().any(|arg| arg == "--dry-run");
    let steps = plan(format);
    let root = workspace_root();

    for step in steps {
        if dry_run {
            println!("{}", step.display());
            continue;
        }
        let status = Command::new(&step.program)
            .args(&step.args)
            .current_dir(&root)
            .status()
            .map_err(|error| format!("failed to run `{}`: {error}", step.display()))?;
        if !status.success() {
            return Err(format!("command `{}` failed with {status}", step.display()));
        }
    }
    Ok(())
}

fn main() -> ExitCode {
    let args: Vec<String> = env::args().skip(1).collect();
    match run_args(&args) {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("xtask: {error}");
            ExitCode::FAILURE
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_all_supported_formats() {
        assert_eq!(DistFormat::parse("tarball").unwrap(), DistFormat::Tarball);
        assert_eq!(DistFormat::parse("deb").unwrap(), DistFormat::Deb);
        assert_eq!(DistFormat::parse("rpm").unwrap(), DistFormat::Rpm);
        assert_eq!(DistFormat::parse("appimage").unwrap(), DistFormat::AppImage);
        assert_eq!(DistFormat::parse("oci").unwrap(), DistFormat::Oci);
        assert!(DistFormat::parse("msi").is_err());
    }

    #[test]
    fn dry_run_plans_succeed_for_all_formats() {
        for format in ["tarball", "deb", "rpm", "appimage", "oci"] {
            let args = vec!["dist".into(), format.into(), "--dry-run".into()];
            run_args(&args).unwrap();
        }
    }

    #[test]
    fn packaging_assets_exist() {
        let root = workspace_root();
        assert!(root.join("packaging/linux/otak.desktop").is_file());
        assert!(root.join("packaging/linux/otak.svg").is_file());
        assert!(root.join("packaging/oci/Dockerfile.otak").is_file());
    }
}
