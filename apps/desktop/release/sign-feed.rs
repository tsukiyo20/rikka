//! Local signing step. The package builder has already checked every asset.
use std::{env, fs, path::PathBuf};

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let mut args = env::args_os().skip(1);
    let manifest = PathBuf::from(args.next().ok_or("missing manifest")?);
    let secret = fs::read_to_string(args.next().ok_or("missing key path")?)?;
    let bytes = fs::read(&manifest)?;
    let signature = nsh_updater::sign(secret.trim(), &bytes)?;
    nsh_updater::verify(
        &env::var("RIKKA_UPDATE_PUBLIC_KEY")?,
        &bytes,
        signature.as_bytes(),
    )?;
    fs::write(
        manifest.with_extension("json.sig"),
        format!("{signature}\n"),
    )?;
    Ok(())
}
