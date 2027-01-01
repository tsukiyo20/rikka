use super::*;
use ring::signature::KeyPair;

#[test]
fn sqlite_persists_identity_devices_2d_positions_displays_and_settings() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let db = dir.path().join(DB_NAME);

    let mut vault = load_from_path(&db)?;
    let pubkey = vault.key()?.public_key().as_ref().to_vec();
    assert!(vault.trusted.is_empty());
    assert!(vault.share_enabled);
    assert!(!vault.hide_offline);

    assert!(vault.keyboard);
    vault.keyboard = false;
    assert!(!vault.options.all_paused);
    vault.options.all_paused = true;
    assert!(vault.mac_shortcuts);
    vault.mac_shortcuts = false;
    vault.options.block_send.insert("peer-1".into());
    vault.options.block_receive.insert("peer-1".into());
    vault.options.game.insert("peer-1".into());
    vault.options.direct_files = Some("peer-1".into());
    vault
        .options
        .drop_destinations
        .insert("peer-1".into(), crate::DropDestination::Desktop);
    vault.options.clipboard.insert("peer-1".into());
    vault.options.speed.insert("peer-1".into(), 125);
    vault.options.fullscreen = true;
    vault.options.corners = true;
    vault.share_enabled = false;
    vault.hide_offline = true;
    vault.beta_updates = true;
    vault.theme_mode = ThemeMode::Dark;
    vault.language = LanguagePref::Ja;
    vault.local_hidden_displays.insert("disp-2".into());
    vault.share_config = ShareConfig::new(Edge::Top, 1000)?;
    vault.trusted.insert(
        "peer-1".into(),
        TrustedDevice {
            name: "StudioMac".into(),
            os: "macos".into(),
            edge: Edge::Left,
            pos: Some((-1440, 240)),
            hidden: false,
            displays: vec![DisplayInfo {
                probe: Default::default(),
                id: "d1".into(),
                name: "Built-in Retina".into(),
                x: 0,
                y: 0,
                width: 1440,
                height: 900,
                scale: 2.0,
                primary: true,
                hidden: false,
            }],
        },
    );
    vault.trusted.insert(
        "peer-2".into(),
        TrustedDevice {
            name: "GamingPC".into(),
            os: "windows".into(),
            edge: Edge::Bottom,
            pos: Some((0, 1440)),
            hidden: true,
            displays: vec![],
        },
    );
    save_to_path(&db, &vault)?;

    let reloaded = load_from_path(&db)?;
    assert_eq!(reloaded.key()?.public_key().as_ref(), pubkey.as_slice());
    assert!(!reloaded.share_enabled);
    assert!(!reloaded.keyboard);
    assert!(reloaded.options.direct_files.is_none());
    vault.options.direct_files = None;
    assert_eq!(vault.options, reloaded.options);
    assert!(!reloaded.mac_shortcuts);
    assert!(reloaded.hide_offline);
    assert!(reloaded.beta_updates);
    assert_eq!(reloaded.theme_mode, ThemeMode::Dark);
    assert_eq!(reloaded.language, LanguagePref::Ja);
    assert!(reloaded.local_hidden_displays.contains("disp-2"));
    assert_eq!(reloaded.share_config, ShareConfig::new(Edge::Top, 1000)?);
    assert_eq!(reloaded.trusted["peer-1"].pos, Some((-1440, 240)));
    assert_eq!(reloaded.trusted["peer-1"].displays.len(), 1);
    assert!(reloaded.trusted["peer-2"].hidden);

    let mut next = reloaded;
    next.trusted.remove("peer-1");
    save_to_path(&db, &next)?;
    let after_revoke = load_from_path(&db)?;
    assert!(after_revoke.options.direct_files.is_none());
    assert!(after_revoke.options.drop_destinations.is_empty());
    assert!(after_revoke.options.game.is_empty());
    assert!(
        after_revoke.options.block_send.is_empty() && after_revoke.options.block_receive.is_empty()
    );
    assert!(after_revoke.options.clipboard.is_empty() && after_revoke.options.speed.is_empty());
    assert_eq!(after_revoke.trusted.len(), 1);
    assert!(!after_revoke.trusted.contains_key("peer-1"));
    Ok(())
}
#[cfg(unix)]
#[test]
fn migrate_identity_and_reject_damage() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let db = dir.path().join(DB_NAME);
    let v = Vault::new()?;
    open_db(&db)?.execute("INSERT INTO meta VALUES('identity_secret',?1)", [&v.secret])?;
    assert_eq!(
        load_from_path(&db)?.key()?.public_key().as_ref(),
        v.key()?.public_key().as_ref()
    );
    let mut blob: Vec<u8> = open_db(&db)?.query_row(
        "SELECT value FROM meta WHERE key='identity_secret'",
        [],
        |r| r.get(0),
    )?;
    assert!(blob.starts_with(ENVELOPE));
    assert!(
        !std::fs::read(&db)?
            .windows(v.secret.len())
            .any(|w| w == v.secret)
    );
    *blob.last_mut().unwrap() ^= 1;
    assert!(unprotect_secret(&db, &blob).is_err());
    std::fs::remove_file(db.with_extension("identity-key"))?;
    assert!(load_from_path(&db).is_err());
    Ok(())
}

#[test]
fn damaged_settings_or_missing_identity_cannot_reset_grants() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let path = dir.path().join(DB_NAME);
    let vault = load_from_path(&path)?;
    for key in ["options", "share_enabled"] {
        open_db(&path)?.execute("UPDATE settings SET value='broken' WHERE key=?1", [key])?;
        assert!(load_from_path(&path).is_err());
        save_to_path(&path, &vault)?;
    }
    open_db(&path)?.execute("DELETE FROM meta WHERE key='identity_secret'", [])?;
    assert!(load_from_path(&path).is_err());
    assert!(load_from_path(&path).is_err());
    Ok(())
}

#[test]
fn migrations_roll_back_and_reject_newer_versions() -> Result<()> {
    let mut conn = Connection::open_in_memory()?;
    conn.execute_batch("CREATE TABLE devices(id TEXT, pos_y INTEGER); PRAGMA user_version=1;")?;
    assert!(migrate(&mut conn).is_err());
    assert!(conn.prepare("SELECT pos_x FROM devices").is_err());
    conn.pragma_update(None, "user_version", SCHEMA_VERSION + 1)?;
    assert!(migrate(&mut conn).is_err());
    Ok(())
}

#[test]
fn vault_debug_redacts_secret_and_panel_version_bounds_prevent_overflow() -> Result<()> {
    let vault = Vault::new()?;
    let formatted = format!("{vault:?}");
    assert!(formatted.contains("[redacted]"));
    assert!(!formatted.contains(&format!("{:?}", vault.secret)));

    let mut plan = crate::PanelPlan {
        version: (u64::MAX / 2 - 1, true),
        ..Default::default()
    };
    assert!(!plan.valid());
    plan.version = (u64::MAX / 2 - 2, true);
    assert!(plan.valid());
    Ok(())
}

#[test]
fn cli_enabled_is_opt_in_across_restarts_and_upgrades() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let db = dir.path().join(DB_NAME);
    let mut vault = load_from_path(&db)?;
    assert!(!vault.cli_enabled);
    for enabled in [true, false, true] {
        vault.cli_enabled = enabled;
        save_to_path(&db, &vault)?;
        vault = load_from_path(&db)?;
        assert_eq!(vault.cli_enabled, enabled);
    }
    open_db(&db)?.execute("DELETE FROM settings WHERE key='cli_enabled'", [])?;
    assert!(!load_from_path(&db)?.cli_enabled);
    Ok(())
}

#[test]
fn verbose_input_is_opt_in_across_restarts_and_upgrades() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let db = dir.path().join(DB_NAME);
    let mut vault = load_from_path(&db)?;
    assert!(!vault.verbose_input);
    for enabled in [true, false, true] {
        vault.verbose_input = enabled;
        save_to_path(&db, &vault)?;
        vault = load_from_path(&db)?;
        assert_eq!(vault.verbose_input, enabled);
    }
    open_db(&db)?.execute("DELETE FROM settings WHERE key='verbose_input'", [])?;
    assert!(!load_from_path(&db)?.verbose_input);
    Ok(())
}

#[test]
fn stable_return_snapshot_includes_wal_and_rejects_future_schema() -> Result<()> {
    let temp = tempfile::tempdir()?;
    let dir = temp.path();
    let db = open_db(&dir.join(DB_NAME))?;
    db.execute("INSERT INTO settings VALUES ('test', 'saved')", [])?;
    backup_for_return(dir)?;
    db.pragma_update(None, "user_version", 3)?;
    assert!(backup_for_return(dir).is_err());
    let backup = Connection::open(dir.join("before-stable.db"))?;
    assert_eq!(
        backup.query_row("SELECT value FROM settings WHERE key='test'", [], |r| {
            r.get::<_, String>(0)
        })?,
        "saved"
    );
    Ok(())
}
