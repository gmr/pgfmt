use std::fs;
use std::io::{self, IsTerminal, Read, Write};
use std::path::{Path, PathBuf};
use std::process::ExitCode;

use clap::Parser;
use libpgfmt::error::FormatError;
use libpgfmt::style::Style;

#[derive(Parser)]
#[command(name = "pgfmt", version, about = "Format PostgreSQL SQL statements")]
struct Cli {
    /// SQL files to format (reads stdin if none given)
    files: Vec<PathBuf>,

    /// Formatting style
    #[arg(long, default_value = "aweber")]
    style: Style,

    /// Check if files are already formatted (exit 1 if not)
    #[arg(long)]
    check: bool,

    /// Format files in place
    #[arg(short, long = "inplace", conflicts_with = "check")]
    inplace: bool,
}

fn format_sql(sql: &str, style: Style) -> Result<String, String> {
    libpgfmt::format(sql, style).map_err(|e| match e {
        // The inner message is already prefixed with "Syntax error at ...".
        FormatError::Syntax(msg) => msg,
        other => other.to_string(),
    })
}

/// Replace the file atomically: write a temporary file next to the target,
/// then rename it over the target. A failed write leaves the original intact.
/// The target is canonicalized so a symlink stays a symlink.
fn write_inplace(path: &Path, contents: &str) -> io::Result<()> {
    let target = fs::canonicalize(path)?;
    let permissions = fs::metadata(&target)?.permissions();
    let mut tmp_name = target.file_name().unwrap_or_default().to_os_string();
    tmp_name.push(format!(".pgfmt-tmp.{}", std::process::id()));
    let tmp = target.with_file_name(tmp_name);

    // create_new refuses an existing file or symlink at the temporary path.
    // On unix the file starts as 0600, so it is never more open than the
    // original while it holds the new contents.
    let mut options = fs::OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
    let mut file = options.open(&tmp)?;

    let result = file
        .write_all(contents.as_bytes())
        .and_then(|()| file.set_permissions(permissions))
        .and_then(|()| fs::rename(&tmp, &target));
    if result.is_err() {
        let _ = fs::remove_file(&tmp);
    }
    result
}

/// Format one input. An `Err` is a failure of this input only, not of the
/// run: the caller prints the message and continues with the next input.
fn process(name: &str, sql: &str, path: Option<&Path>, cli: &Cli) -> Result<(), String> {
    if sql.trim().is_empty() {
        return Ok(());
    }
    let formatted = format_sql(sql, cli.style).map_err(|msg| format!("{name}: {msg}"))?;
    if cli.check {
        if formatted.trim() != sql.trim() {
            return Err(format!("Would reformat: {name}"));
        }
    } else if cli.inplace {
        let path = path.expect("run() rejects --inplace without files");
        write_inplace(path, &formatted).map_err(|e| format!("{name}: {e}"))?;
    } else {
        println!("{formatted}");
    }
    Ok(())
}

fn run() -> Result<ExitCode, String> {
    let cli = Cli::parse();

    if cli.inplace && cli.files.is_empty() {
        return Err("--inplace requires at least one file".to_string());
    }

    // Print each failure as it happens, so stderr stays in step with stdout.
    let mut all_ok = true;
    let mut report = |result: Result<(), String>| {
        if let Err(msg) = result {
            eprintln!("{msg}");
            all_ok = false;
        }
    };

    if cli.files.is_empty() {
        if io::stdin().is_terminal() {
            return Err("no input files and stdin is a terminal".to_string());
        }
        let mut sql = String::new();
        io::stdin()
            .read_to_string(&mut sql)
            .map_err(|e| e.to_string())?;
        report(process("<stdin>", &sql, None, &cli));
    } else {
        for path in &cli.files {
            let name = path.display().to_string();
            report(
                fs::read_to_string(path)
                    .map_err(|e| format!("{name}: {e}"))
                    .and_then(|sql| process(&name, &sql, Some(path), &cli)),
            );
        }
    }

    if all_ok {
        Ok(ExitCode::SUCCESS)
    } else {
        Ok(ExitCode::FAILURE)
    }
}

fn main() -> ExitCode {
    match run() {
        Ok(code) => code,
        Err(msg) => {
            eprintln!("pgfmt: {msg}");
            ExitCode::FAILURE
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn syntax_error_is_not_double_prefixed() {
        let err = format_sql("1 SELECT random();", Style::default()).unwrap_err();
        assert!(err.starts_with("Syntax error at "), "{err}");
    }

    #[cfg(unix)]
    #[test]
    fn write_inplace_keeps_mode_and_symlink() {
        use std::os::unix::fs::PermissionsExt;
        let dir = std::env::temp_dir().join(format!("pgfmt-test-{}", std::process::id()));
        fs::create_dir_all(&dir).unwrap();
        let file = dir.join("a.sql");
        let link = dir.join("link.sql");
        fs::write(&file, "old").unwrap();
        fs::set_permissions(&file, fs::Permissions::from_mode(0o640)).unwrap();
        std::os::unix::fs::symlink(&file, &link).unwrap();

        write_inplace(&link, "new").unwrap();

        assert_eq!(fs::read_to_string(&file).unwrap(), "new");
        assert!(
            fs::symlink_metadata(&link)
                .unwrap()
                .file_type()
                .is_symlink()
        );
        assert_eq!(
            fs::metadata(&file).unwrap().permissions().mode() & 0o777,
            0o640
        );
        assert_eq!(
            fs::read_dir(&dir).unwrap().count(),
            2,
            "temp file left behind"
        );
        fs::remove_dir_all(&dir).unwrap();
    }
}
