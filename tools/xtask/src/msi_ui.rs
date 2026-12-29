//! Add branded native Windows Installer dialogs and bitmaps to a wixl database.
use crate::{Result, repo_root};
use std::fs;
use std::path::Path;
use std::process::{Command, Stdio};

fn solid_bmp(width: u32, height: u32, rgb: (u8, u8, u8)) -> Vec<u8> {
    let (r, g, b) = rgb;
    let row_bytes = (width as usize) * 3;
    let pad = (4 - (row_bytes % 4)) % 4;
    let mut pixel_data = Vec::with_capacity((row_bytes + pad) * height as usize);
    for _ in 0..height {
        for _ in 0..width {
            pixel_data.extend_from_slice(&[b, g, r]);
        }
        pixel_data.extend(std::iter::repeat_n(0u8, pad));
    }
    let file_size = 54u32 + pixel_data.len() as u32;
    let mut out = Vec::with_capacity(file_size as usize);
    out.extend_from_slice(b"BM");
    out.extend_from_slice(&file_size.to_le_bytes());
    out.extend_from_slice(&0u16.to_le_bytes());
    out.extend_from_slice(&0u16.to_le_bytes());
    out.extend_from_slice(&54u32.to_le_bytes());
    out.extend_from_slice(&40u32.to_le_bytes());
    out.extend_from_slice(&width.to_le_bytes());
    out.extend_from_slice(&height.to_le_bytes());
    out.extend_from_slice(&1u16.to_le_bytes());
    out.extend_from_slice(&24u16.to_le_bytes());
    out.extend_from_slice(&0u32.to_le_bytes());
    out.extend_from_slice(&(pixel_data.len() as u32).to_le_bytes());
    out.extend_from_slice(&2835u32.to_le_bytes());
    out.extend_from_slice(&2835u32.to_le_bytes());
    out.extend_from_slice(&0u32.to_le_bytes());
    out.extend_from_slice(&0u32.to_le_bytes());
    out.extend_from_slice(&pixel_data);
    out
}

fn render_bmp(
    assets_dir: &Path,
    svg_name: &str,
    out_path: &Path,
    width: u32,
    height: u32,
    fallback_rgb: (u8, u8, u8),
) -> Result<()> {
    let svg = assets_dir.join(svg_name);
    if svg.is_file() {
        let png = out_path.with_extension("png");
        let r1 = Command::new("sips")
            .args(["-s", "format", "png"])
            .arg(&svg)
            .arg("--out")
            .arg(&png)
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status();
        if matches!(r1, Ok(s) if s.success()) && png.is_file() {
            let r2 = Command::new("sips")
                .args([
                    "-s",
                    "format",
                    "bmp",
                    "-z",
                    &height.to_string(),
                    &width.to_string(),
                ])
                .arg(&png)
                .arg("--out")
                .arg(out_path)
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .status();
            let _ = fs::remove_file(&png);
            if matches!(r2, Ok(s) if s.success()) && out_path.is_file() {
                return Ok(());
            }
        }
    }
    fs::write(out_path, solid_bmp(width, height, fallback_rgb))?;
    Ok(())
}

fn export_table(msi: &Path, table: &str) -> Result<Vec<String>> {
    let out = Command::new("msiinfo")
        .arg("export")
        .arg(msi)
        .arg(table)
        .output()?;
    if !out.status.success() {
        return Err(format!("msiinfo export {table} failed").into());
    }
    Ok(String::from_utf8(out.stdout)?
        .lines()
        .map(str::to_owned)
        .collect())
}

fn write_table(
    msi: &Path,
    table: &str,
    columns: &str,
    types: &str,
    keys: &str,
    rows: &[Vec<String>],
) -> Result<()> {
    let tmp = tempfile::tempdir()?;
    let path = tmp.path().join(format!("{table}.idt"));
    let mut lines = Vec::with_capacity(rows.len() + 3);
    lines.push(columns.split_whitespace().collect::<Vec<_>>().join("\t"));
    lines.push(types.split_whitespace().collect::<Vec<_>>().join("\t"));
    let mut key_line = vec![table];
    key_line.extend(keys.split_whitespace());
    lines.push(key_line.join("\t"));
    for row in rows {
        lines.push(row.join("\t"));
    }
    let body = lines
        .into_iter()
        .map(|l| format!("{l}\r\n"))
        .collect::<String>();
    fs::write(&path, body.as_bytes())?;
    let status = Command::new("msibuild")
        .arg(msi)
        .arg("-i")
        .arg(&path)
        .status()?;
    if !status.success() {
        return Err(format!("msibuild -i {table}.idt failed").into());
    }
    Ok(())
}

fn append_table(msi: &Path, table: &str, extra: Vec<Vec<String>>) -> Result<()> {
    let lines = export_table(msi, table)?;
    let (header, types, keys) = (&lines[0], &lines[1], &lines[2]);
    let keys_tail = keys.split_once('\t').map_or("", |(_, k)| k);
    let mut rows: Vec<Vec<String>> = lines[3..]
        .iter()
        .map(|l| l.split('\t').map(str::to_owned).collect())
        .collect();
    rows.extend(extra);
    write_table(msi, table, header, types, keys_tail, &rows)
}

fn replace_row(
    msi: &Path,
    table: &str,
    matcher: impl Fn(&[String]) -> bool,
    column: usize,
    change: impl Fn(&str) -> String,
) -> Result<()> {
    let lines = export_table(msi, table)?;
    let (header, types, keys) = (&lines[0], &lines[1], &lines[2]);
    let keys_tail = keys.split_once('\t').map_or("", |(_, k)| k);
    let mut rows: Vec<Vec<String>> = lines[3..]
        .iter()
        .map(|l| l.split('\t').map(str::to_owned).collect())
        .collect();
    let mut matched = 0usize;
    for row in &mut rows {
        if matcher(row) {
            row[column] = change(&row[column]);
            matched += 1;
        }
    }
    if matched != 1 {
        return Err(format!("expected 1 matching row in {table}, found {matched}").into());
    }
    write_table(msi, table, header, types, keys_tail, &rows)
}

fn r(items: &[&str]) -> Vec<String> {
    items.iter().map(|s| (*s).to_string()).collect()
}

pub fn install_ui(msi: &Path, stable: bool) -> Result<()> {
    if stable {
        replace_row(
            msi,
            "Upgrade",
            |row| {
                row.last().map(String::as_str) == Some("WIX_DOWNGRADE_DETECTED")
                    && row.get(4).map(String::as_str) == Some("2")
            },
            4,
            |_| "1".into(),
        )?;
        replace_row(
            msi,
            "LaunchCondition",
            |row| row.first().map(String::as_str) == Some("NOT WIX_DOWNGRADE_DETECTED"),
            0,
            |cond| format!(r#"{cond} OR RIKKA_RETURN_STABLE = "1""#),
        )?;
        replace_row(
            msi,
            "Property",
            |row| row.first().map(String::as_str) == Some("SecureCustomProperties"),
            1,
            |props| format!("{props};RIKKA_RETURN_STABLE"),
        )?;
    }

    let assets_dir = repo_root()?.join("apps/desktop/release/assets");
    let msi_abs = fs::canonicalize(msi)?;
    {
        let tmp = tempfile::tempdir()?;
        let bin_dir = tmp.path().join("Binary");
        fs::create_dir(&bin_dir)?;
        render_bmp(
            &assets_dir,
            "msi-dialog.svg",
            &bin_dir.join("DialogBmp.bmp"),
            493,
            312,
            (245, 245, 247),
        )?;
        render_bmp(
            &assets_dir,
            "msi-banner.svg",
            &bin_dir.join("BannerBmp.bmp"),
            493,
            58,
            (245, 245, 247),
        )?;
        let idt = tmp.path().join("Binary.idt");
        fs::write(
            &idt,
            "Name\tData\r\ns72\tv0\r\nBinary\tName\r\nDialogBmp\tDialogBmp.bmp\r\nBannerBmp\tBannerBmp.bmp\r\n",
        )?;
        let status = Command::new("msibuild")
            .arg(&msi_abs)
            .arg("-i")
            .arg(&idt)
            .current_dir(tmp.path())
            .status()?;
        if !status.success() {
            return Err("msibuild -i Binary.idt failed".into());
        }
    }

    let mut dialogs: Vec<Vec<String>> = Vec::new();
    let mut controls: Vec<Vec<String>> = Vec::new();
    let mut events: Vec<Vec<String>> = Vec::new();

    #[allow(clippy::too_many_arguments)]
    let add_ctrl = |dialogs: &[Vec<String>],
                    controls: &mut Vec<Vec<String>>,
                    name: &str,
                    kind: &str,
                    x: i32,
                    y: i32,
                    w: i32,
                    h: i32,
                    label: &str,
                    next_id: &str,
                    prop: &str,
                    flags: i32| {
        let dlg = dialogs.last().unwrap()[0].clone();
        controls.push(vec![
            dlg,
            name.into(),
            kind.into(),
            x.to_string(),
            y.to_string(),
            w.to_string(),
            h.to_string(),
            flags.to_string(),
            prop.into(),
            label.into(),
            next_id.into(),
            String::new(),
        ]);
    };

    let add_btn = |dialogs: &[Vec<String>],
                   controls: &mut Vec<Vec<String>>,
                   events: &mut Vec<Vec<String>>,
                   name: &str,
                   x: i32,
                   label: &str,
                   next_id: &str,
                   actions: &[(&str, &str)]| {
        add_ctrl(
            dialogs,
            controls,
            name,
            "PushButton",
            x,
            243,
            66,
            18,
            label,
            next_id,
            "",
            3,
        );
        let dlg = dialogs.last().unwrap()[0].clone();
        for (idx, &(ev, val)) in actions.iter().enumerate() {
            events.push(vec![
                dlg.clone(),
                name.into(),
                ev.into(),
                val.into(),
                "1".into(),
                (idx + 1).to_string(),
            ]);
        }
    };

    let hero_dialog = |dialogs: &mut Vec<Vec<String>>,
                       controls: &mut Vec<Vec<String>>,
                       name: &str,
                       first: &str,
                       default: &str,
                       cancel: &str,
                       title: &str,
                       desc: &str| {
        dialogs.push(r(&[
            name,
            "50",
            "50",
            "370",
            "270",
            "3",
            "Rikka Setup",
            first,
            default,
            cancel,
        ]));
        add_ctrl(
            dialogs,
            controls,
            "Backdrop",
            "Bitmap",
            0,
            0,
            370,
            234,
            "DialogBmp",
            "",
            "",
            1,
        );
        add_ctrl(
            dialogs,
            controls,
            "Title",
            "Text",
            135,
            22,
            220,
            28,
            &format!("{{\\TitleFont}}{title}"),
            "",
            "",
            0x10003,
        );
        add_ctrl(
            dialogs,
            controls,
            "Info",
            "Text",
            135,
            56,
            220,
            44,
            &format!("{{\\BodyFont}}{desc}"),
            "",
            "",
            0x10003,
        );
        add_ctrl(
            dialogs,
            controls,
            "Separator",
            "Line",
            0,
            234,
            370,
            1,
            "",
            "",
            "",
            3,
        );
    };

    let banner_dialog = |dialogs: &mut Vec<Vec<String>>,
                         controls: &mut Vec<Vec<String>>,
                         name: &str,
                         first: &str,
                         default: &str,
                         cancel: &str,
                         title: &str,
                         desc: &str| {
        dialogs.push(r(&[
            name,
            "50",
            "50",
            "370",
            "270",
            "3",
            "Rikka Setup",
            first,
            default,
            cancel,
        ]));
        add_ctrl(
            dialogs,
            controls,
            "Banner",
            "Bitmap",
            0,
            0,
            370,
            44,
            "BannerBmp",
            "",
            "",
            1,
        );
        add_ctrl(
            dialogs,
            controls,
            "Title",
            "Text",
            16,
            7,
            290,
            16,
            &format!("{{\\BannerTitleFont}}{title}"),
            "",
            "",
            0x10003,
        );
        add_ctrl(
            dialogs,
            controls,
            "Info",
            "Text",
            16,
            23,
            290,
            18,
            &format!("{{\\MutedFont}}{desc}"),
            "",
            "",
            0x10003,
        );
        add_ctrl(
            dialogs,
            controls,
            "BannerLine",
            "Line",
            0,
            44,
            370,
            1,
            "",
            "",
            "",
            3,
        );
        add_ctrl(
            dialogs,
            controls,
            "Separator",
            "Line",
            0,
            234,
            370,
            1,
            "",
            "",
            "",
            3,
        );
    };

    // 1. Welcome
    hero_dialog(
        &mut dialogs,
        &mut controls,
        "Welcome",
        "Next",
        "Next",
        "Cancel",
        "Welcome to Rikka",
        "Control your Mac, Windows, and Linux computers seamlessly with one mouse and keyboard.",
    );
    add_ctrl(
        &dialogs,
        &mut controls,
        "Bullet1",
        "Text",
        135,
        110,
        10,
        20,
        "{\\AccentFont}>",
        "",
        "",
        0x10003,
    );
    add_ctrl(
        &dialogs,
        &mut controls,
        "Feature1",
        "Text",
        147,
        110,
        208,
        20,
        "{\\BodyFont}Low-latency LAN mouse & keyboard sharing",
        "",
        "",
        0x10003,
    );
    add_ctrl(
        &dialogs,
        &mut controls,
        "Bullet2",
        "Text",
        135,
        132,
        10,
        20,
        "{\\AccentFont}>",
        "",
        "",
        0x10003,
    );
    add_ctrl(
        &dialogs,
        &mut controls,
        "Feature2",
        "Text",
        147,
        132,
        208,
        20,
        "{\\BodyFont}2D drag-and-drop multi-display layout",
        "",
        "",
        0x10003,
    );
    add_ctrl(
        &dialogs,
        &mut controls,
        "Bullet3",
        "Text",
        135,
        154,
        10,
        20,
        "{\\AccentFont}>",
        "",
        "",
        0x10003,
    );
    add_ctrl(
        &dialogs,
        &mut controls,
        "Feature3",
        "Text",
        147,
        154,
        208,
        20,
        "{\\BodyFont}Instant clipboard & file transfer",
        "",
        "",
        0x10003,
    );
    add_ctrl(
        &dialogs,
        &mut controls,
        "ScopeNote",
        "Text",
        135,
        196,
        220,
        26,
        "{\\MutedFont}Installs for your current Windows account without administrator privileges.",
        "",
        "",
        0x10003,
    );
    add_btn(
        &dialogs,
        &mut controls,
        &mut events,
        "Next",
        220,
        "Next >",
        "Cancel",
        &[("NewDialog", "Location")],
    );
    add_btn(
        &dialogs,
        &mut controls,
        &mut events,
        "Cancel",
        292,
        "Cancel",
        "Next",
        &[("EndDialog", "Exit")],
    );

    // 2. Install location
    banner_dialog(
        &mut dialogs,
        &mut controls,
        "Location",
        "Path",
        "Next",
        "Cancel",
        "Choose Install Location",
        "Select the folder where Rikka should be installed.",
    );
    add_ctrl(
        &dialogs,
        &mut controls,
        "Label",
        "Text",
        20,
        66,
        330,
        14,
        "Installation folder",
        "",
        "",
        3,
    );
    add_ctrl(
        &dialogs,
        &mut controls,
        "Path",
        "PathEdit",
        20,
        84,
        252,
        19,
        "",
        "Browse",
        "INSTALLDIR",
        3,
    );
    add_ctrl(
        &dialogs,
        &mut controls,
        "Browse",
        "PushButton",
        278,
        84,
        72,
        19,
        "Browse...",
        "Back",
        "",
        3,
    );
    add_ctrl(
        &dialogs,
        &mut controls,
        "Hint",
        "Text",
        20,
        118,
        330,
        42,
        "{\\MutedFont}Rikka will be added to your Start menu. You can configure launch at login and pair nearby computers when you first open Rikka.",
        "",
        "",
        3,
    );
    events.push(r(&[
        "Location",
        "Browse",
        "SpawnDialog",
        "Folders",
        "1",
        "1",
    ]));
    add_btn(
        &dialogs,
        &mut controls,
        &mut events,
        "Back",
        148,
        "< Back",
        "Next",
        &[("NewDialog", "Welcome")],
    );
    add_btn(
        &dialogs,
        &mut controls,
        &mut events,
        "Next",
        220,
        "Next >",
        "Cancel",
        &[("SetTargetPath", "INSTALLDIR"), ("NewDialog", "Confirm")],
    );
    add_btn(
        &dialogs,
        &mut controls,
        &mut events,
        "Cancel",
        292,
        "Cancel",
        "Path",
        &[("EndDialog", "Exit")],
    );

    // 3. Folder picker
    banner_dialog(
        &mut dialogs,
        &mut controls,
        "Folders",
        "Drive",
        "Choose",
        "Cancel",
        "Change Destination Folder",
        "Browse to the destination folder.",
    );
    add_ctrl(
        &dialogs,
        &mut controls,
        "Drive",
        "DirectoryCombo",
        20,
        58,
        252,
        70,
        "",
        "Up",
        "INSTALLDIR",
        3 + 0x20000,
    );
    add_ctrl(
        &dialogs,
        &mut controls,
        "Up",
        "PushButton",
        278,
        58,
        72,
        18,
        "Up",
        "List",
        "",
        3,
    );
    events.push(r(&["Folders", "Up", "DirectoryListUp", "0", "1", "1"]));
    add_ctrl(
        &dialogs,
        &mut controls,
        "List",
        "DirectoryList",
        20,
        82,
        330,
        108,
        "",
        "Path",
        "INSTALLDIR",
        3,
    );
    add_ctrl(
        &dialogs,
        &mut controls,
        "Path",
        "PathEdit",
        20,
        198,
        330,
        18,
        "",
        "Choose",
        "INSTALLDIR",
        3,
    );
    add_btn(
        &dialogs,
        &mut controls,
        &mut events,
        "Choose",
        220,
        "Select",
        "Cancel",
        &[("SetTargetPath", "INSTALLDIR"), ("EndDialog", "Return")],
    );
    add_btn(
        &dialogs,
        &mut controls,
        &mut events,
        "Cancel",
        292,
        "Cancel",
        "Drive",
        &[("Reset", "0"), ("EndDialog", "Return")],
    );

    // 4. Ready to install
    banner_dialog(
        &mut dialogs,
        &mut controls,
        "Confirm",
        "Install",
        "Install",
        "Cancel",
        "Ready to Install Rikka",
        "Review your installation folder, then click Install to begin.",
    );
    add_ctrl(
        &dialogs,
        &mut controls,
        "DestLabel",
        "Text",
        20,
        68,
        330,
        14,
        "{\\MutedFont}Destination folder:",
        "",
        "",
        3,
    );
    add_ctrl(
        &dialogs,
        &mut controls,
        "Destination",
        "Text",
        20,
        86,
        330,
        44,
        "[INSTALLDIR]",
        "",
        "",
        3,
    );
    add_ctrl(
        &dialogs,
        &mut controls,
        "ReadyHint",
        "Text",
        20,
        142,
        330,
        40,
        "{\\MutedFont}Setup will install Rikka for your current Windows account and create a Start menu shortcut.",
        "",
        "",
        3,
    );
    add_btn(
        &dialogs,
        &mut controls,
        &mut events,
        "Back",
        148,
        "< Back",
        "Install",
        &[("NewDialog", "Location")],
    );
    add_btn(
        &dialogs,
        &mut controls,
        &mut events,
        "Install",
        220,
        "Install",
        "Cancel",
        &[("EndDialog", "Return")],
    );
    add_btn(
        &dialogs,
        &mut controls,
        &mut events,
        "Cancel",
        292,
        "Cancel",
        "Back",
        &[("EndDialog", "Exit")],
    );

    // 5. Complete
    hero_dialog(
        &mut dialogs,
        &mut controls,
        "Complete",
        "Open",
        "Open",
        "Close",
        "Rikka is ready",
        "Installation is complete. Open Rikka to arrange your screens and pair nearby computers.",
    );
    add_ctrl(
        &dialogs,
        &mut controls,
        "CompleteHint",
        "Text",
        135,
        114,
        220,
        40,
        "{\\MutedFont}Rikka will stay handy in your system tray so you can pause or switch layouts anytime.",
        "",
        "",
        0x10003,
    );
    add_btn(
        &dialogs,
        &mut controls,
        &mut events,
        "Open",
        220,
        "Open Rikka",
        "Close",
        &[("DoAction", "LaunchRikka"), ("EndDialog", "Return")],
    );
    add_btn(
        &dialogs,
        &mut controls,
        &mut events,
        "Close",
        292,
        "Close",
        "Open",
        &[("EndDialog", "Return")],
    );

    write_table(
        msi,
        "Dialog",
        "Dialog HCentering VCentering Width Height Attributes Title Control_First Control_Default Control_Cancel",
        "s72 i2 i2 i2 i2 I4 L128 s50 S50 S50",
        "Dialog",
        &dialogs,
    )?;
    write_table(
        msi,
        "Control",
        "Dialog_ Control Type X Y Width Height Attributes Property Text Control_Next Help",
        "s72 s50 s20 i2 i2 i2 i2 I4 S50 L0 S50 L50",
        "Dialog_ Control",
        &controls,
    )?;
    write_table(
        msi,
        "ControlEvent",
        "Dialog_ Control_ Event Argument Condition Ordering",
        "s72 s50 s50 L255 S255 I2",
        "Dialog_ Control_ Event Argument Condition",
        &events,
    )?;
    write_table(
        msi,
        "TextStyle",
        "TextStyle FaceName Size Color StyleBits",
        "s72 l32 i2 I4 I2",
        "TextStyle",
        &[
            r(&["BodyFont", "Segoe UI", "9", "2039069", ""]),
            r(&["MutedFont", "Segoe UI", "9", "7564910", ""]),
            r(&["TitleFont", "Segoe UI", "14", "2039069", "1"]),
            r(&["BannerTitleFont", "Segoe UI", "11", "2039069", "1"]),
            r(&["AccentFont", "Segoe UI", "9", "12609280", "1"]),
        ],
    )?;

    let status = Command::new("msibuild")
        .arg(msi)
        .arg("-q")
        .arg("UPDATE `InstallExecuteSequence` SET `Sequence` = 1501 WHERE `Action` = 'RemoveExistingProducts'")
        .status()?;
    if !status.success() {
        return Err("msibuild InstallExecuteSequence update failed".into());
    }
    append_table(msi, "Property", vec![r(&["DefaultUIFont", "BodyFont"])])?;
    append_table(
        msi,
        "CustomAction",
        vec![r(&["LaunchRikka", "210", "RikkaExe", "", ""])],
    )?;
    append_table(
        msi,
        "InstallUISequence",
        vec![
            r(&["Welcome", "NOT Installed AND UILevel = 5", "1250"]),
            r(&["Complete", "NOT Installed AND UILevel = 5", "-1"]),
        ],
    )?;
    Ok(())
}

pub fn cli(args: &[String]) -> Result<()> {
    match args {
        [msi] => install_ui(Path::new(msi), false),
        [msi, flag] if flag == "--stable" => install_ui(Path::new(msi), true),
        _ => Err("usage: cargo xtask msi-ui <msi> [--stable]".into()),
    }
}
