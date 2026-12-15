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
    ServerDeb,
    ServerRpm,
    ServerOci,
    TuiDeb,
    TuiRpm,
    TuiAppImage,
    TuiOci,
    MapDeb,
    MapRpm,
    MapAppImage,
    MapFlatpak,
}

impl DistFormat {
    fn parse(raw: &str) -> Result<Self, String> {
        match raw {
            "tarball" | "tgz" => Ok(Self::Tarball),
            "deb" => Ok(Self::Deb),
            "rpm" => Ok(Self::Rpm),
            "appimage" => Ok(Self::AppImage),
            "oci" | "docker" => Ok(Self::Oci),
            "server-deb" => Ok(Self::ServerDeb),
            "server-rpm" => Ok(Self::ServerRpm),
            "server-oci" => Ok(Self::ServerOci),
            "tui-deb" => Ok(Self::TuiDeb),
            "tui-rpm" => Ok(Self::TuiRpm),
            "tui-appimage" => Ok(Self::TuiAppImage),
            "tui-oci" => Ok(Self::TuiOci),
            "map-deb" => Ok(Self::MapDeb),
            "map-rpm" => Ok(Self::MapRpm),
            "map-appimage" => Ok(Self::MapAppImage),
            "map-flatpak" => Ok(Self::MapFlatpak),
            other => Err(format!(
                "unknown dist format `{other}` (expected tarball, deb, rpm, appimage, oci, server-*, tui-*, or map-*)"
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
    "Usage: cargo xtask dist <format> [--dry-run]\n\nFormats:\n  tarball     Build release CLI archive in target/dist/\n  deb         Build CLI Debian package via cargo-deb\n  rpm         Build CLI RPM package via cargo-generate-rpm\n  appimage    Build CLI AppImage via linuxdeploy\n  oci         Build static musl OCI image ghcr.io/openhatos/otak\n  server-deb  Build otak-server Debian package via cargo-deb\n  server-rpm  Build otak-server RPM package via cargo-generate-rpm\n  server-oci  Build static musl OCI image ghcr.io/openhatos/otak-server"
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
        DistFormat::ServerDeb | DistFormat::ServerRpm | DistFormat::ServerOci => {
            plan_server(format)
        }
        DistFormat::TuiDeb | DistFormat::TuiRpm | DistFormat::TuiAppImage | DistFormat::TuiOci => {
            plan_tui(format)
        }
        DistFormat::MapDeb
        | DistFormat::MapRpm
        | DistFormat::MapAppImage
        | DistFormat::MapFlatpak => plan_map(format),
    }
}

fn plan_map(format: DistFormat) -> Vec<Step> {
    match format {
        DistFormat::MapDeb => vec![Step::new(
            "cargo",
            &[
                "deb",
                "--locked",
                "-p",
                "otak-map",
                "--output",
                "target/dist",
            ],
        )],
        DistFormat::MapRpm => vec![
            Step::new(
                "cargo",
                &["build", "--locked", "--release", "-p", "otak-map"],
            ),
            Step::new(
                "cargo",
                &["generate-rpm", "-p", "apps/otak-map", "-o", "target/dist"],
            ),
        ],
        DistFormat::MapAppImage => vec![
            Step::new(
                "cargo",
                &["build", "--locked", "--release", "-p", "otak-map"],
            ),
            Step::new(
                "linuxdeploy",
                &[
                    "--appdir",
                    "target/dist/otak-map.AppDir",
                    "--executable",
                    "target/release/otak-map",
                    "--desktop-file",
                    "packaging/linux/io.github.openhatos.Otak.desktop",
                    "--icon-file",
                    "packaging/linux/otak.svg",
                    "--output",
                    "appimage",
                ],
            ),
        ],
        DistFormat::MapFlatpak => vec![
            Step::new(
                "flatpak-cargo-generator",
                &["Cargo.lock", "-o", "packaging/flatpak/cargo-sources.json"],
            ),
            Step::new(
                "flatpak-builder",
                &[
                    "--force-clean",
                    "--repo=target/dist/flatpak-repo",
                    "target/dist/flatpak-build",
                    "packaging/flatpak/io.github.openhatos.Otak.yml",
                ],
            ),
        ],
        _ => unreachable!("non-map format passed to plan_map"),
    }
}

fn plan_tui(format: DistFormat) -> Vec<Step> {
    match format {
        DistFormat::TuiDeb => vec![Step::new(
            "cargo",
            &[
                "deb",
                "--locked",
                "-p",
                "otak-tui",
                "--output",
                "target/dist",
            ],
        )],
        DistFormat::TuiRpm => vec![
            Step::new(
                "cargo",
                &["build", "--locked", "--release", "-p", "otak-tui"],
            ),
            Step::new(
                "cargo",
                &["generate-rpm", "-p", "apps/otak-tui", "-o", "target/dist"],
            ),
        ],
        DistFormat::TuiAppImage => vec![
            Step::new(
                "cargo",
                &["build", "--locked", "--release", "-p", "otak-tui"],
            ),
            Step::new(
                "linuxdeploy",
                &[
                    "--appdir",
                    "target/dist/otak-tui.AppDir",
                    "--executable",
                    "target/release/otak-tui",
                    "--desktop-file",
                    "packaging/linux/otak-tui.desktop",
                    "--icon-file",
                    "packaging/linux/otak.svg",
                    "--output",
                    "appimage",
                ],
            ),
        ],
        DistFormat::TuiOci => vec![Step::new(
            "docker",
            &[
                "build",
                "-f",
                "packaging/oci/Dockerfile.otak-tui",
                "-t",
                "ghcr.io/openhatos/otak-tui:local",
                ".",
            ],
        )],
        _ => unreachable!("non-tui format passed to plan_tui"),
    }
}

fn plan_server(format: DistFormat) -> Vec<Step> {
    match format {
        DistFormat::ServerDeb => vec![Step::new(
            "cargo",
            &[
                "deb",
                "--locked",
                "-p",
                "otak-server",
                "--output",
                "target/dist",
            ],
        )],
        DistFormat::ServerRpm => vec![
            Step::new(
                "cargo",
                &["build", "--locked", "--release", "-p", "otak-server"],
            ),
            Step::new(
                "cargo",
                &[
                    "generate-rpm",
                    "-p",
                    "apps/otak-server",
                    "-o",
                    "target/dist",
                ],
            ),
        ],
        DistFormat::ServerOci => vec![Step::new(
            "docker",
            &[
                "build",
                "-f",
                "packaging/oci/Dockerfile.otak-server",
                "-t",
                "ghcr.io/openhatos/otak-server:local",
                ".",
            ],
        )],
        _ => unreachable!("non-server format passed to plan_server"),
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
        assert_eq!(
            DistFormat::parse("server-deb").unwrap(),
            DistFormat::ServerDeb
        );
        assert_eq!(
            DistFormat::parse("server-rpm").unwrap(),
            DistFormat::ServerRpm
        );
        assert_eq!(
            DistFormat::parse("server-oci").unwrap(),
            DistFormat::ServerOci
        );
        assert!(DistFormat::parse("msi").is_err());
    }

    #[test]
    fn dry_run_plans_succeed_for_all_formats() {
        for format in [
            "tarball",
            "deb",
            "rpm",
            "appimage",
            "oci",
            "server-deb",
            "server-rpm",
            "server-oci",
            "tui-deb",
            "tui-rpm",
            "tui-appimage",
            "tui-oci",
            "map-deb",
            "map-rpm",
            "map-appimage",
            "map-flatpak",
        ] {
            let args = vec!["dist".into(), format.into(), "--dry-run".into()];
            run_args(&args).unwrap();
        }
    }

    #[test]
    fn packaging_assets_exist() {
        let root = workspace_root();
        for rel in [
            "packaging/linux/otak.desktop",
            "packaging/linux/otak-tui.desktop",
            "packaging/linux/io.github.openhatos.Otak.desktop",
            "packaging/linux/io.github.openhatos.Otak.metainfo.xml",
            "packaging/linux/otak.svg",
            "packaging/flatpak/io.github.openhatos.Otak.yml",
            "packaging/helm/otak-server/Chart.yaml",
            "packaging/helm/otak-server/values.yaml",
            "packaging/helm/otak-server/templates/deployment.yaml",
            "packaging/helm/otak-server/templates/service.yaml",
            "packaging/helm/otak-server/templates/pvc.yaml",
            "docs/packaging/signing-custody.md",
            ".github/workflows/publish-repos.yml",
            ".github/workflows/docs.yml",
            ".github/workflows/release.yml",
            "packaging/oci/Dockerfile.otak",
            "packaging/oci/Dockerfile.otak-server",
            "packaging/oci/Dockerfile.otak-tui",
            "packaging/compose/compose.yaml",
            "packaging/compose/server.toml",
            "packaging/systemd/otak-server.service",
            "packaging/systemd/otak-server.sysusers",
            "packaging/systemd/otak-server.tmpfiles",
        ] {
            assert!(root.join(rel).is_file(), "missing packaging asset: {rel}");
        }

        let unit = std::fs::read_to_string(root.join("packaging/systemd/otak-server.service"))
            .expect("read systemd unit");
        assert!(unit.contains("User=otak"));
        assert!(unit.contains("ProtectSystem=strict"));
        assert!(unit.contains("NoNewPrivileges=yes"));

        let compose = std::fs::read_to_string(root.join("packaging/compose/compose.yaml"))
            .expect("read compose.yaml");
        assert!(compose.contains("ghcr.io/openhatos/otak-server"));
        assert!(compose.contains("8089:8089"));
        assert!(compose.contains("8443:8443"));
        assert!(compose.contains("8446:8446"));
    }
}
