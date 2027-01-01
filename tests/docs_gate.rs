//! The gate and what runs it: `tests/scripts/lines.sh` reads every file of
//! Rust code that git tracks, `tests/scripts/check.sh` is the four steps of
//! the gate: the format, the lints, the tests and the line count. The CI
//! builds the pages of the web interface before it compiles the binary, runs
//! the script, builds the image of the two architectures, and makes the
//! Release of a tag. The scripts are executable as git holds them.

use std::path::Path;
use std::process::Command;

const ROOT: &str = env!("CARGO_MANIFEST_DIR");

fn read(relative: &str) -> String {
    let path = Path::new(ROOT).join(relative);
    std::fs::read_to_string(&path).unwrap_or_else(|error| panic!("{}: {error}", path.display()))
}

/// Every file of Rust code that git tracks is under `src` or `tests`, and
/// `tests/scripts/lines.sh` reads exactly those two directories.
#[test]
fn the_gate_reads_every_tracked_rust_file() {
    let tracked = Command::new("git")
        .args(["ls-files", "*.rs"])
        .current_dir(ROOT)
        .output()
        .expect("git is there");
    assert!(tracked.status.success(), "git ls-files ran");
    let tracked = String::from_utf8(tracked.stdout).expect("names are text");
    let mut files: Vec<&str> = tracked.lines().filter(|line| !line.is_empty()).collect();
    assert!(files.len() > 100, "{} tracked files of Rust", files.len());
    files.sort_unstable();
    for file in &files {
        assert!(
            file.starts_with("src/") || file.starts_with("tests/"),
            "{file} is tracked, and lines.sh reads src and tests alone"
        );
    }

    let counted = Command::new("bash")
        .arg("tests/scripts/lines.sh")
        .current_dir(ROOT)
        .output()
        .expect("bash is there");
    assert!(
        counted.status.success(),
        "tests/scripts/lines.sh: {}",
        String::from_utf8_lossy(&counted.stdout)
    );
}

/// The CI runs the script of the gate, on the toolchain and the runners the
/// workflow pins, the image job builds what the Dockerfile copies, for a tag
/// alone, and the release job makes the Release of the commits of the tag.
#[test]
fn the_ci_runs_what_the_gate_runs() {
    let workflow = read(".github/workflows/ci.yml");

    // The gate is one script; the CI runs it.
    assert!(workflow.contains("- run: tests/scripts/check.sh"));

    // The pages of the web interface are built into the binary, and nothing
    // built is tracked: the gate compiles the binary, and so does every
    // release build, so each builds the pages first from `ui/`, with the
    // package manager the sources name.
    let tracked = Command::new("git")
        .args(["ls-files", "ui/dist"])
        .current_dir(ROOT)
        .output()
        .expect("git is there");
    assert!(
        tracked.stdout.is_empty(),
        "nothing built is tracked: {}",
        String::from_utf8_lossy(&tracked.stdout)
    );
    assert!(read(".gitignore").contains("/ui/dist"));
    let package = read("ui/package.json");
    assert!(
        package.contains("\"packageManager\": \"pnpm@"),
        "the package manager is named by the sources"
    );
    let from = |opening: &str, closing: &str| {
        &workflow
            [workflow.find(opening).expect("a job")..workflow.find(closing).expect("the job after")]
    };
    for (job, compiled) in [
        (
            from("\n  check:\n", "\n  audit:\n"),
            "tests/scripts/check.sh",
        ),
        (
            from("\n  build:\n", "\n  image:\n"),
            "cargo build --release",
        ),
    ] {
        assert!(
            job.contains("actions/setup-node@v7") && job.contains("node-version: 24"),
            "the pages are built before {compiled}"
        );
        let installed = job
            .find("pnpm install --frozen-lockfile")
            .unwrap_or_else(|| panic!("the pages are installed before {compiled}"));
        let built = job
            .find("pnpm build")
            .unwrap_or_else(|| panic!("the pages are built before {compiled}"));
        let cargo = job
            .find(compiled)
            .unwrap_or_else(|| panic!("{compiled} is run"));
        assert!(
            installed < built && built < cargo,
            "the pages are built before {compiled}"
        );
    }
    let check = read("tests/scripts/check.sh");
    assert!(check.contains("cargo fmt --check"));
    assert!(check.contains("cargo clippy --all-targets --locked -- -D warnings"));
    assert!(check.contains("cargo test --locked"));
    assert!(check.contains("tests/scripts/lines.sh"));

    // The toolchain of every job, in one place.
    assert!(workflow.contains("TOOLCHAIN: \"1.100.1\""));

    // Each architecture on a runner of that architecture, no emulation.
    assert!(workflow.contains("runner: ubuntu-24.04"));
    assert!(workflow.contains("runner: ubuntu-24.04-arm"));
    assert!(workflow.contains("target: x86_64-unknown-linux-musl"));
    assert!(workflow.contains("target: aarch64-unknown-linux-musl"));

    // The image job waits for the gate, the audit and both builds, and may
    // publish nothing but packages.
    assert!(workflow.contains("needs: [check, audit, build]"));
    assert!(workflow.contains("packages: write"));
    let top = &workflow[..workflow.find("jobs:").expect("the jobs")];
    assert!(
        top.contains("permissions:\n  contents: read"),
        "the workflow reads the repository, and nothing more: the image and the Release have rights of their own"
    );
    assert!(
        !top.contains("packages:") && !top.contains("contents: write"),
        "the top holds no right to publish and no right to write"
    );

    // The audit of the dependencies against the advisories of RustSec.
    assert!(workflow.contains("cargo audit --deny warnings"));

    // What the Dockerfile copies is what the builds put down: the binary per
    // architecture, moved from the artifact to `dist/linux/<arch>`.
    assert!(workflow.contains(
        "for arch in amd64 arm64; do mv \"dist/linux/homie-$arch\" \"dist/linux/$arch\"; done"
    ));
    // The context of the image is the root of the repository, where the
    // binaries are, and the Dockerfile is named where it is.
    assert!(workflow.contains("--file deploy/image/Dockerfile --metadata-file metadata.json ."));
    let dockerfile = read("deploy/image/Dockerfile");
    // The binary is executable whatever the mode of the file in the context:
    // an artifact of the CI keeps none.
    assert!(dockerfile.contains("COPY --chmod=0755 dist/linux/${TARGETARCH}/homie /homie"));
    // The image is run, and what it prints of the CRD is compared with the
    // committed one, before anything is pushed.
    let runs = workflow
        .find("docker run --rm homie:check crd | diff - deploy/manifests/crd.json")
        .expect("the image is run");
    let pushes = workflow.find("--push").expect("the image is pushed");
    assert!(runs < pushes, "the image is run before it is pushed");
    // The image is a release: a tag alone publishes it, under its version
    // alone, and the index holds the two architectures and no attestation.
    assert!(workflow.contains("if: startsWith(github.ref, 'refs/tags/')"));
    assert!(workflow.contains("--provenance=false"));
    assert!(!workflow.contains("latest"), "no tag `latest`");
    assert!(!workflow.contains("edge"), "no image of the branch");

    // The Release is made by the CI of the tag alone, after the image, out
    // of the `feat`, the `fix` and the `perf` commits since the tag before:
    // by `git log`, and no script. The job may write the repository, and
    // publishes no package.
    let release = &workflow[workflow
        .find("\n  release:\n")
        .expect("the job of the release")..];
    assert!(release.contains("needs: image"));
    assert!(release.contains("if: startsWith(github.ref, 'refs/tags/')"));
    assert!(
        release.contains("permissions:\n      contents: write"),
        "the job sets the one right it needs"
    );
    assert!(
        !release.contains("packages:"),
        "the Release publishes no package"
    );
    // A section per type, and only for the types there are commits of: the
    // step runs with `-e`, and a section that is empty must not end it.
    for section in [
        "section feat Features",
        "section fix 'Bug Fixes'",
        "section perf Performance",
        "if [ -n \"$lines\" ]; then",
    ] {
        assert!(release.contains(section), "{section}");
    }
    assert!(release.contains("git log --reverse"));
    assert!(
        release.contains("gh release create \"$GITHUB_REF_NAME\" --verify-tag"),
        "the Release is made on the tag, which is there already"
    );
    for base in [
        "gcr.io/distroless/static-debian12:nonroot@sha256:",
        "gcr.io/distroless/base-debian12:nonroot@sha256:",
    ] {
        assert!(dockerfile.contains(base), "{base} pinned by digest");
    }
}

/// A script the CI runs by its name has to be executable as git holds it.
#[test]
fn the_scripts_the_ci_runs_are_executable_as_git_holds_them() {
    let modes = Command::new("git")
        .args(["ls-files", "-s", "--", "tests/scripts/"])
        .current_dir(ROOT)
        .output()
        .expect("git is there");
    assert!(modes.status.success(), "git ls-files ran");
    let modes = String::from_utf8(modes.stdout).expect("text");
    for script in ["check.sh", "lines.sh"] {
        let mode = modes
            .lines()
            .find(|line| line.ends_with(&format!("tests/scripts/{script}")))
            .unwrap_or_else(|| panic!("tests/scripts/{script} is tracked"))
            .split_whitespace()
            .next()
            .unwrap_or_default();
        assert_eq!(mode, "100755", "tests/scripts/{script}");
    }
}
