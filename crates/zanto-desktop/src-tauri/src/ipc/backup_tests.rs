use super::*;
use std::collections::BTreeMap;
use std::fs;
use tempfile::TempDir;

/// What it is, and what it does to the files.
type Step<'a> = (&'a str, &'a dyn Fn(&Home));

const TOKEN: &str = "sk-not-a-real-key";

/// The data folder of one zanto. `start` runs the same code as the app.
struct Home(TempDir);

impl Home {
    fn new() -> Self {
        Home(tempfile::tempdir().unwrap())
    }

    /// With an account, two payments, a dark look and a skill.
    fn with_data() -> (Self, Base) {
        let home = Home::new();
        let base = home.start();
        base.data()
            .unwrap()
            .with_conn(|c| {
                c.execute_batch(
                    "INSERT INTO fin_accounts (workspace, name, type, currency)
                       VALUES ('default', 'Everyday', 'checking', 'USD');
                     INSERT INTO sessions (id, created_at, updated_at) VALUES ('a', 1, 1);",
                )
            })
            .unwrap();
        pay(&base, 1250);
        pay(&base, 399);
        base.settings
            .update(|s| s.theme = zanto_core::settings::Theme::Dark)
            .unwrap();
        fs::create_dir(home.path("skills")).unwrap();
        fs::write(home.path("skills/mine.md"), "first").unwrap();
        (home, base)
    }

    fn path(&self, name: &str) -> PathBuf {
        self.0.path().join(name)
    }

    fn start(&self) -> Base {
        let (base, state) = self.try_start();
        assert_eq!((state.state, state.message), ("ok", None));
        base
    }

    fn try_start(&self) -> (Base, super::super::base::StartState) {
        let base = Base::new(self.0.path(), self.path("zanto.db"));
        let state = base.start();
        (base, state)
    }

    /// The files as they are if zanto ends now, without closing anything.
    fn killed(&self) -> Home {
        let home = Home::new();
        for (name, content) in self.files() {
            fs::create_dir_all(home.path(&name).parent().unwrap()).unwrap();
            fs::write(home.path(&name), content).unwrap();
        }
        home
    }

    /// All files with their content, without those that only say who is reading.
    fn files(&self) -> BTreeMap<String, Vec<u8>> {
        let mut found = BTreeMap::new();
        for folder in ["", "skills", "artifacts"] {
            let Ok(files) = self.path(folder).read_dir() else {
                continue;
            };
            for file in files.map(|f| f.unwrap()) {
                let name = Path::new(folder).join(file.file_name());
                let reading = ["zanto.lock", "zanto.db-shm"].contains(&name.to_str().unwrap());
                if file.file_type().unwrap().is_file() && !reading {
                    found.insert(
                        name.to_str().unwrap().into(),
                        fs::read(file.path()).unwrap(),
                    );
                }
            }
        }
        found
    }

    fn names(&self) -> Vec<String> {
        self.files().into_keys().collect()
    }

    /// The one file whose name starts like this.
    fn only(&self, start: &str) -> PathBuf {
        let found: Vec<_> = self
            .names()
            .into_iter()
            .filter(|n| n.starts_with(start))
            .collect();
        assert_eq!(found.len(), 1, "{start}: {found:?}");
        self.path(&found[0])
    }
}

fn pay(base: &Base, cents: i64) {
    base.data()
        .unwrap()
        .with_conn(|c| {
            c.execute(
                "INSERT INTO fin_transactions
                   (workspace, account_id, amount_minor, direction, transaction_date, created_at)
                 VALUES ('default', (SELECT id FROM fin_accounts), ?1, 'out', '2026-12-01', 0)",
                [cents],
            )
        })
        .unwrap();
}

/// Accounts, payments, their sum, and chats.
fn totals_in(conn: &Connection) -> (i64, i64, i64, i64) {
    conn.query_row(
        "SELECT (SELECT COUNT(*) FROM fin_accounts), COUNT(*), COALESCE(SUM(amount_minor), 0),
                (SELECT COUNT(*) FROM sessions) FROM fin_transactions",
        [],
        |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)),
    )
    .unwrap()
}

fn totals(base: &Base) -> (i64, i64, i64, i64) {
    base.data()
        .unwrap()
        .with_conn(|c| Ok(totals_in(c)))
        .unwrap()
}

const BEFORE: (i64, i64, i64, i64) = (1, 2, 1649, 1);
const LATER: (i64, i64, i64, i64) = (1, 3, 2149, 1);

/// A zanto that was changed after its backup and then ended without closing its data. The
/// restore is prepared, the latest change is only in the `-wal`.
fn prepared() -> Home {
    let (home, base) = Home::with_data();
    let backup = home.path("mine.zantobackup");
    back_up(&base, &backup).unwrap();
    base.settings.update(|s| s.hide_amounts = true).unwrap();
    fs::write(home.path("skills/mine.md"), "second").unwrap();
    let chosen = inspect(&base, &backup).unwrap();
    prepare_restore(&base, &chosen.id, "restore").unwrap();
    pay(&base, 500);
    let home = home.killed();
    assert!(fs::metadata(home.path("zanto.db-wal")).unwrap().len() > 0);
    fs::remove_file(home.path("mine.zantobackup")).unwrap();
    home
}

fn assert_restored(home: &Home) {
    let base = home.start();
    assert_eq!(totals(&base), BEFORE);
    let settings = base.settings.get();
    assert!(!settings.hide_amounts);
    assert_eq!(
        fs::read_to_string(home.path("skills/mine.md")).unwrap(),
        "first"
    );
    assert!(!home.names().iter().any(|n| n.starts_with("restore-")));
    // Nothing of the backup's own table stays.
    let tables = base.data().unwrap().with_conn(|c| {
        c.query_row(
            "SELECT COUNT(*) FROM sqlite_schema WHERE name = 'backup_files'",
            [],
            |r| r.get::<_, i64>(0),
        )
    });
    assert_eq!(tables.unwrap(), 0);
}

#[test]
fn a_restore_brings_back_equal_totals_and_keeps_the_present_data() {
    let home = prepared();
    assert_restored(&home);
    // It stays so at the next start.
    assert_restored(&home.killed());
    assert_restored(&home);

    // The data from before the restore can be restored too, with its settings.
    let base = home.start();
    let copy = home.only("before-restore-");
    let info = inspect(&base, &copy).unwrap();
    assert_eq!((info.accounts, info.transactions, info.chats), (1, 3, 1));
    prepare_restore(&base, &info.id, "restore").unwrap();
    drop(base);
    let base = home.start();
    assert_eq!(totals(&base), LATER);
    assert!(base.settings.get().hide_amounts);
    assert_eq!(
        fs::read_to_string(home.path("skills/mine.md")).unwrap(),
        "second"
    );
}

/// The typed balances of "Pune deposit", which only has those.
fn balances(base: &Base) -> String {
    base.data()
        .unwrap()
        .with_conn(|c| {
            c.query_row(
                "SELECT COALESCE(group_concat(balance_date || ' ' || amount_minor, ', '), '')
                 FROM (SELECT * FROM fin_balances ORDER BY balance_date)",
                [],
                |r| r.get(0),
            )
        })
        .unwrap()
}

fn type_balance(base: &Base, id: Option<i64>, amount: i64, date: &str) -> i64 {
    let args = serde_json::json!({
        "id": id, "name": "Pune deposit", "type": "investment", "currency": "INR",
        "balance": { "amount": amount, "date": date },
    });
    let app = crate::apps::finance::FinanceApp::default();
    app.action(base.data().unwrap(), "save_account", args)
        .unwrap()["id"]
        .as_i64()
        .unwrap()
}

#[test]
fn typed_balances_are_in_a_backup_and_gone_after_delete_everything() {
    let home = Home::new();
    let base = home.start();
    let id = type_balance(&base, None, 2000, "2026-03-03");
    type_balance(&base, Some(id), 3000, "2026-06-03");
    let kept = "2026-03-03 200000, 2026-06-03 300000";
    assert_eq!(balances(&base), kept);
    let backup = home.path("mine.zantobackup");
    back_up(&base, &backup).unwrap();

    type_balance(&base, Some(id), 1, "2026-06-03");
    let chosen = inspect(&base, &backup).unwrap();
    prepare_restore(&base, &chosen.id, "restore").unwrap();
    drop(base);
    let base = home.start();
    assert_eq!(balances(&base), kept);

    prepare_delete(&base, "delete", false, || Ok(())).unwrap();
    drop(base);
    let base = home.start();
    let app = crate::apps::finance::FinanceApp::default();
    let accounts = app
        .query(base.data().unwrap(), "accounts", serde_json::json!({}))
        .unwrap();
    assert_eq!(accounts["accounts"], serde_json::json!([]));
    assert_eq!(balances(&base), "");
}

#[test]
fn a_restore_needs_the_word_and_the_backup_that_was_shown() {
    let (home, base) = Home::with_data();
    let backup = home.path("mine.zantobackup");
    back_up(&base, &backup).unwrap();
    let first = inspect(&base, &backup).unwrap();
    assert_eq!((first.accounts, first.transactions, first.chats), (1, 2, 1));
    assert_eq!(first.date.len(), "2026-12-27 14:05".len());
    assert_eq!(
        prepare_restore(&base, &first.id, "yes"),
        Err("Type \"restore\" to go on.".into())
    );
    let second = inspect(&base, &backup).unwrap();
    assert!(prepare_restore(&base, &first.id, "restore").is_err());
    // A refused file takes the choice away.
    assert!(inspect(&base, &home.path("skills/mine.md")).is_err());
    assert!(prepare_restore(&base, &second.id, "restore").is_err());
    assert!(!home.path(PENDING).exists());
    assert_eq!(totals(&base), BEFORE);
}

#[test]
fn a_file_that_is_no_good_backup_changes_nothing() {
    let (home, base) = Home::with_data();
    let elsewhere = tempfile::tempdir().unwrap();
    let file = elsewhere.path().join("mine.zantobackup");
    back_up(&base, &file).unwrap();
    let good = fs::read(&file).unwrap();
    let changed = |sql: &str| {
        fs::write(&file, &good).unwrap();
        let conn = Connection::open(&file).unwrap();
        conn.execute_batch(sql).unwrap();
        conn.close().unwrap();
    };
    let before = home.files();
    let refused = |reason: &str| {
        let source = fs::read(&file).unwrap();
        let error = inspect(&base, &file).unwrap_err();
        assert!(error.contains(reason), "{error}");
        assert_eq!(fs::read(&file).unwrap(), source);
        assert!(home.files() == before, "{reason}: {:?}", home.names());
    };

    for random in ["", "only some words, and no database at all"] {
        fs::write(&file, random).unwrap();
        refused("isn't a backup of zanto");
    }
    fs::write(&file, &good[..good.len() / 2]).unwrap();
    refused("is damaged");
    fs::write(&file, &good[..good.len() - 4096]).unwrap();
    refused("is damaged");
    fs::write(&file, &good[..100]).unwrap();
    refused("is damaged");
    changed("PRAGMA user_version = 99");
    refused("a newer zanto");
    changed("UPDATE fin_schema SET version = 99");
    refused("a newer zanto");
    changed("PRAGMA application_id = 7");
    refused("isn't a backup of zanto");
    changed("DROP TABLE fin_transactions; CREATE TABLE fin_transactions (amount REAL)");
    refused("test version");
    fs::remove_file(&file).unwrap();
    let other = Connection::open(&file).unwrap();
    other.execute_batch("CREATE TABLE songs (x)").unwrap();
    other.close().unwrap();
    refused("isn't a backup of zanto");
    changed("INSERT INTO backup_files VALUES ('skills/a.md', 1)");
    refused("is damaged");
    changed("CREATE TRIGGER t AFTER INSERT ON fin_transactions BEGIN UPDATE fin_transactions SET amount_minor = 1; END");
    refused("is damaged");
    changed("DROP VIEW fin_ledger; CREATE VIEW fin_ledger AS SELECT 1");
    refused("is damaged");
    // Never ends if anyone reads it.
    changed("DROP TABLE sessions; CREATE VIEW sessions AS WITH RECURSIVE n(title) AS (SELECT 1 UNION ALL SELECT 1 FROM n) SELECT title, 1 AS workspace, 1 AS created_at FROM n");
    refused("is damaged");
    changed("DROP TABLE sessions; CREATE TABLE sessions (host TEXT)");
    refused("is damaged");
    // An index that doesn't fit its table: only the full check finds this.
    changed(
        "UPDATE sessions SET title = 'x'; CREATE INDEX i ON sessions (title);
         PRAGMA writable_schema = ON;
         UPDATE sqlite_schema SET sql = 'CREATE INDEX i ON sessions (workspace)' WHERE name = 'i'",
    );
    refused("is damaged");
    fs::write(&file, &good).unwrap();
    let wal = beside(&file, "-wal");
    fs::write(&wal, "the latest changes").unwrap();
    refused("latest changes are missing");
    fs::remove_file(wal).unwrap();

    assert!(inspect(&base, elsewhere.path()).is_err(), "a folder");
    assert!(inspect(&base, &elsewhere.path().join("gone")).is_err());
    assert!(home.files() == before);
    assert!(inspect(&base, &file).is_ok(), "the good one still works");
}

#[test]
fn a_restore_that_was_stopped_is_finished_at_the_next_start() {
    let db = |home: &Home| open_checked(&home.path("zanto.db")).unwrap().0;
    let stopped: [Step; 6] = [
        ("before it began", &|_| {}),
        ("while copying the present data", &|home| {
            fs::write(home.path("before-restore.part"), "half").unwrap()
        }),
        ("after copying it", &|home| {
            let base = Base::new(home.0.path(), home.path("zanto.db"));
            keep_copy(&base, &db(home), "before-restore").unwrap();
        }),
        ("after closing it", &|home| close(db(home)).unwrap()),
        ("while setting damaged data aside", &|home| {
            fs::remove_file(home.path("zanto.db")).unwrap()
        }),
        ("after setting it aside", &|home| {
            remove_database(&home.path("zanto.db")).unwrap()
        }),
    ];
    for (step, stop) in stopped {
        println!("{step}");
        let home = prepared();
        stop(&home);
        if !home.path("zanto.db").exists() {
            // Without a copy of them, the present settings and skills stay.
            assert_eq!(totals(&home.start()), BEFORE);
            continue;
        }
        assert_restored(&home);
        let copies = copies(&home.path("zanto.db"));
        let newest = Connection::open(home.path(&copies[0].name)).unwrap();
        assert_eq!(totals_in(&newest), LATER);
    }
}

#[test]
fn if_a_step_fails_the_present_data_stays() {
    let failing: [Step; 4] = [
        ("the copy can't be written", &|home| {
            fs::create_dir_all(home.path("before-restore.part/x")).unwrap()
        }),
        ("the backup was cut off since", &|home| {
            let whole = fs::read(home.path(PENDING)).unwrap();
            fs::write(home.path(PENDING), &whole[..whole.len() / 2]).unwrap();
        }),
        ("the backup is from a newer zanto", &|home| {
            let conn = Connection::open(home.path(PENDING)).unwrap();
            conn.pragma_update(None, "user_version", 99).unwrap();
        }),
        ("the backup is empty", &|home| {
            fs::write(home.path(PENDING), "").unwrap()
        }),
    ];
    for (step, fail) in failing {
        println!("{step}");
        let home = prepared();
        fail(&home);
        let (base, state) = home.try_start();
        assert_eq!(state.state, "ok");
        assert!(state.message.unwrap().contains("Your data is as before."));
        assert_eq!(totals(&base), LATER);
        assert!(base.settings.get().hide_amounts);
        assert!(!home.names().iter().any(|n| n.starts_with("before-")));
        // Later data is never replaced by a restore that failed once.
        drop(base);
        assert_eq!(totals(&home.start()), LATER);
    }
}

#[test]
fn settings_stay_in_the_backup_until_they_are_written() {
    let home = prepared();
    let base = Base::new(home.0.path(), home.path("zanto.db"));
    // Stops it while the present data is copied, which takes longest.
    fs::create_dir_all(home.path("before-restore.part/x")).unwrap();
    assert!(replace_data(&base, &home.path(PENDING)).is_err());
    fs::remove_dir_all(home.path("before-restore.part")).unwrap();
    assert_restored(&home);

    // Stopped after they were written: the next start keeps them.
    let home = prepared();
    let conn = Connection::open(home.path(PENDING)).unwrap();
    let files = saved_files(&conn).unwrap();
    write_files(&Base::new(home.0.path(), home.path("zanto.db")), files).unwrap();
    conn.execute_batch("DROP TABLE backup_files").unwrap();
    drop(conn);
    assert_restored(&home);
}

#[test]
fn settings_that_cant_be_read_dont_stop_a_restore() {
    let home = prepared();
    let conn = Connection::open(home.path(PENDING)).unwrap();
    let change = "UPDATE backup_files SET content = ?1 WHERE name = 'settings.json'";
    conn.execute(change, [b"{".as_slice()]).unwrap();
    let (base, state) = home.try_start();
    assert_eq!((state.state, totals(&base)), ("ok", BEFORE));
    assert!(state.message.unwrap().contains("not all of your settings"));

    // What zanto doesn't know isn't taken over.
    let home = prepared();
    let conn = Connection::open(home.path(PENDING)).unwrap();
    let foreign = br#"{"version": 1, "theme": "dark", "surprise": "on"}"#;
    conn.execute(change, [foreign.as_slice()]).unwrap();
    drop(conn);
    assert_restored(&home);
    let settings = fs::read_to_string(home.path("settings.json")).unwrap();
    assert!(!settings.contains("surprise"), "{settings}");
}

#[test]
fn what_a_link_leads_to_is_not_changed() {
    use std::os::unix::fs::symlink;
    let elsewhere = tempfile::tempdir().unwrap();
    let (home, base) = Home::with_data();
    let file = elsewhere.path().join("mine.zantobackup");
    let theirs = elsewhere.path().join("theirs.md");
    back_up(&base, &file).unwrap();
    fs::write(&theirs, "their text").unwrap();
    fs::remove_file(home.path("skills/mine.md")).unwrap();
    symlink(&theirs, home.path("skills/mine.md")).unwrap();
    let info = inspect(&base, &file).unwrap();
    prepare_restore(&base, &info.id, "restore").unwrap();
    drop(base);
    assert_restored(&home);
    assert_eq!(fs::read_to_string(&theirs).unwrap(), "their text");
    // The copy made before has the text of the link.
    let copy = Connection::open(home.only("before-restore-")).unwrap();
    assert_eq!(saved_file(&copy, "skills/mine.md").unwrap(), b"their text");

    // The folder itself is a link.
    fs::remove_dir_all(home.path("skills")).unwrap();
    symlink(elsewhere.path(), home.path("skills")).unwrap();
    let base = home.start();
    prepare_delete(&base, "delete", false, || Ok(())).unwrap();
    drop(base);
    home.start();
    assert!(theirs.exists());
    assert!(!home.path("skills").is_symlink());
}

#[test]
fn a_database_is_moved_after_what_lies_beside_it() {
    let home = Home::new();
    fs::write(home.path("a.db"), "data").unwrap();
    fs::write(home.path("a.db-wal"), "latest").unwrap();
    fs::create_dir_all(home.path("b.db-wal/x")).unwrap();
    assert!(move_database(&home.path("a.db"), &home.path("b.db")).is_err());
    assert!(home.path("a.db").exists() && home.path("a.db-wal").exists());
}

#[test]
fn finance_data_of_a_newer_zanto_stays_closed_and_unchanged() {
    let (home, base) = Home::with_data();
    let newer = |c: &Connection| c.execute("UPDATE fin_schema SET version = 99", []);
    base.data().unwrap().with_conn(newer).unwrap();
    drop(base);
    let before = home.files();
    let (base, state) = home.try_start();
    assert_eq!(state.state, "newer");
    assert!(base.data().is_err());
    drop(base);
    assert!(home.files() == before);
}

#[test]
fn data_that_another_program_has_open_is_not_replaced() {
    let home = prepared();
    let other = Connection::open(home.path("zanto.db")).unwrap();
    assert_eq!(totals_in(&other), LATER);
    let (base, state) = home.try_start();
    assert_eq!(state.state, "ok");
    assert!(state.message.unwrap().contains("Another program"));
    assert_eq!(totals(&base), LATER);
    assert!(copies(&base.path).is_empty());
}

#[test]
fn a_restore_replaces_damaged_data_and_keeps_its_files() {
    let home = prepared();
    fs::write(home.path("zanto.db"), "broken, but maybe not lost").unwrap();
    // With a good one, SQLite could still read everything.
    fs::write(home.path("zanto.db-wal"), "broken too").unwrap();
    let base = home.start();
    assert_eq!(totals(&base), BEFORE);
    let kept = copies(&base.path).remove(0).name;
    assert!(kept.starts_with(DAMAGED));
    assert_eq!(
        fs::read(home.path(&kept)).unwrap(),
        b"broken, but maybe not lost"
    );
    assert_eq!(
        fs::read(home.path(&format!("{kept}-wal"))).unwrap(),
        b"broken too"
    );
    // There is no copy of these, so they aren't replaced.
    assert!(base.settings.get().hide_amounts);
    assert_eq!(
        fs::read_to_string(home.path("skills/mine.md")).unwrap(),
        "second"
    );
    drop(base);
    assert_eq!(totals(&home.start()), BEFORE);
}

#[test]
fn a_backup_moves_everything_to_another_mac() {
    let (_old, base) = Home::with_data();
    let there = tempfile::tempdir().unwrap();
    let file = there.path().join("mine.zantobackup");
    back_up(&base, &file).unwrap();
    let new = Home::new();
    let base = new.start();
    let chosen = inspect(&base, &file).unwrap();
    prepare_restore(&base, &chosen.id, " restore ").unwrap();
    drop(base);
    assert_restored(&new);
    let settings = new.start().settings.get();
    assert_eq!(settings.theme, zanto_core::settings::Theme::Dark);
    assert_eq!(settings.backup.last, Some(chosen.date));
}

#[test]
fn a_backup_names_one_time_also_when_the_clock_moves_on() {
    let (_home, base) = Home::with_data();
    let there = tempfile::tempdir().unwrap();
    let file = there.path().join("mine.zantobackup");
    // A minute later each time it is read.
    let now = std::cell::Cell::new(1_800_000_000);
    back_up_at(&base, &file, &|| now.replace(now.get() + 60)).unwrap();
    let date = inspect(&base, &file).unwrap().date;
    let copied = saved_file(&Connection::open(&file).unwrap(), "settings.json").unwrap();
    let copied: Settings = serde_json::from_slice(&copied).unwrap();
    assert_eq!(copied.backup.last.as_ref(), Some(&date));
    assert_eq!(base.settings.get().backup.last, Some(date));
}

#[test]
fn a_backup_holds_no_key_and_nothing_beside_the_data() {
    let (home, base) = Home::with_data();
    let settings = format!(r#"{{"version": 1, "theme": "dark", "api_key": "{TOKEN}"}}"#);
    fs::write(home.path("settings.json"), settings).unwrap();
    base.settings.update(|_| {}).unwrap();
    fs::create_dir(home.path("artifacts")).unwrap();
    fs::write(home.path("artifacts/index.json"), "[]").unwrap();
    fs::write(home.path("skills/notes.txt"), "[]").unwrap();
    let file = home.path("mine.zantobackup");
    back_up(&base, &file).unwrap();
    let content = fs::read(&file).unwrap();
    assert!(!content
        .windows(TOKEN.len())
        .any(|part| part == TOKEN.as_bytes()));
    let names: Vec<String> = Connection::open(&file)
        .unwrap()
        .prepare("SELECT name FROM backup_files ORDER BY name")
        .unwrap()
        .query_map([], |r| r.get(0))
        .unwrap()
        .map(|n| n.unwrap())
        .collect();
    assert_eq!(names, ["date", "settings.json", "skills/mine.md"]);
}

#[test]
fn names_in_a_backup_are_no_paths() {
    let (home, base) = Home::with_data();
    let file = home.path("mine.zantobackup");
    back_up(&base, &file).unwrap();
    let conn = Connection::open(&file).unwrap();
    let absolute = format!("skills/{}", home.path("out.md").display());
    for name in ["skills/../out.md", &absolute, "../out.md", "skills/a.sh"] {
        conn.execute("INSERT INTO backup_files VALUES (?1, x'78')", [name])
            .unwrap();
    }
    drop(conn);
    let chosen = inspect(&base, &file).unwrap();
    prepare_restore(&base, &chosen.id, "restore").unwrap();
    drop(base);
    home.start();
    assert!(!home.path("out.md").exists());
    assert_eq!(fs::read_dir(home.path("skills")).unwrap().count(), 1);
}

#[test]
fn a_backup_that_fails_leaves_the_older_one() {
    let (home, base) = Home::with_data();
    let there = tempfile::tempdir().unwrap();
    let file = there.path().join("mine.zantobackup");
    back_up(&base, &file).unwrap();
    let made = base.settings.get().backup.last;
    assert!(made.is_some());
    base.settings.update(|s| s.backup.last = None).unwrap();
    let older = fs::read(&file).unwrap();
    pay(&base, 500);

    let rights = |mode| {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(there.path(), fs::Permissions::from_mode(mode)).unwrap()
    };
    rights(0o500);
    let error = back_up(&base, &file).unwrap_err();
    rights(0o700);
    assert!(error.contains("isn't allowed to save there"), "{error}");
    assert_eq!(fs::read(&file).unwrap(), older);
    assert_eq!(fs::read_dir(there.path()).unwrap().count(), 1);
    assert_eq!(base.settings.get().backup.last, None);

    let gone = there.path().join("gone/mine.zantobackup");
    assert!(back_up(&base, &gone).unwrap_err().contains("isn't there"));
    // Never onto a file of zanto.
    assert!(back_up(&base, &home.path("zanto.db")).is_err());
    assert!(!home.path("backup.part").exists());

    // The next one takes the place of the older one.
    back_up(&base, &file).unwrap();
    assert_eq!(totals_in(&Connection::open(&file).unwrap()), LATER);
    assert_eq!(totals(&base), LATER);
}

#[test]
fn a_backup_without_data_to_save_is_an_error() {
    let (home, base) = Home::with_data();
    fs::rename(home.path("zanto.db"), home.path("moved.db")).unwrap();
    assert!(back_up(&base, &home.path("mine.zantobackup")).is_err());
    assert!(!home.path("mine.zantobackup").exists());
    assert!(!home.path("zanto.db").exists());
}

/// Besides the data: copies, and files zanto must not touch.
fn with_more_files() -> (Home, Base) {
    let (home, base) = Home::with_data();
    fs::create_dir(home.path("artifacts")).unwrap();
    fs::create_dir(home.path("changed-files")).unwrap();
    for name in [
        "changed-files/2026-12-01-090000-plan.txt",
        "before-update-2026-12-01-090000.db",
        "zanto-damaged-2026-12-01-090000.db",
        "zanto-damaged-2026-12-01-090000.db-wal",
        "settings-beta.json",
        "settings-damaged-2026-12-01-090000.json",
        "restore-check.db",
        "notes of mine.db",
        "skills/mine.txt",
        "artifacts/index.json",
    ] {
        fs::write(home.path(name), "x").unwrap();
    }
    (home, base)
}
const NOT_OURS: [&str; 3] = [
    "artifacts/index.json",
    "notes of mine.db",
    "skills/mine.txt",
];

#[test]
fn delete_everything_leaves_only_what_isnt_zantos() {
    let (home, base) = with_more_files();
    let before = home.files();
    let keys = std::cell::Cell::new(0);
    let delete_keys = || {
        keys.set(keys.get() + 1);
        Ok(())
    };
    assert!(prepare_delete(&base, "restore", false, delete_keys).is_err());
    assert_eq!(keys.get(), 0);
    let locked = || Err("The keychain can't be changed".to_string());
    for keep in [true, false] {
        let error = prepare_delete(&base, "delete", keep, locked).unwrap_err();
        assert!(error.starts_with("Your data was not deleted."), "{error}");
    }
    // Without the copy the user wants, nothing is deleted.
    let in_the_way = home.path("before-delete.part");
    fs::create_dir_all(in_the_way.join("x")).unwrap();
    let error = prepare_delete(&base, "delete", true, delete_keys).unwrap_err();
    assert!(error.starts_with("Nothing was deleted."), "{error}");
    assert_eq!(keys.get(), 0);
    fs::remove_dir_all(in_the_way).unwrap();
    assert!(home.files() == before);
    fs::write(home.path("before-restore.part"), "half").unwrap();

    prepare_delete(&base, "delete", false, delete_keys).unwrap();
    assert_eq!(keys.get(), 1);
    pay(&base, 500);
    let home = home.killed();
    let base = home.start();
    assert_eq!(totals(&base), (0, 0, 0, 0));
    assert_eq!(base.settings.get().theme, Default::default());
    drop(base);
    let mut left = NOT_OURS.to_vec();
    left.extend(["settings.json", "zanto.db"]);
    left.sort();
    assert_eq!(home.names(), left);

    // Only once.
    let base = home.start();
    base.settings.update(|s| s.hide_amounts = true).unwrap();
    drop(base);
    assert!(home.start().settings.get().hide_amounts);
}

#[test]
fn delete_everything_can_keep_a_copy_that_works() {
    let (home, base) = with_more_files();
    prepare_delete(&base, "delete", true, || Ok(())).unwrap();
    let home = home.killed();
    let base = home.start();
    assert_eq!(totals(&base), (0, 0, 0, 0));
    assert!(!home.path("skills/mine.md").exists());
    for kept in [
        "before-update-",
        "settings-beta",
        "zanto-damaged-2026-12-01-090000.db-wal",
    ] {
        home.only(kept);
    }
    let info = inspect(&base, &home.only("before-delete-")).unwrap();
    prepare_restore(&base, &info.id, "restore").unwrap();
    drop(base);
    assert_restored(&home);
}

#[test]
fn while_something_cant_be_deleted_the_data_stays_closed() {
    let (home, base) = Home::with_data();
    prepare_delete(&base, "delete", false, || Ok(())).unwrap();
    drop(base);
    // A folder in the place of a file: it can't be deleted.
    let in_the_way = home.path("settings.json.new");
    fs::create_dir(&in_the_way).unwrap();
    let (base, state) = home.try_start();
    assert_eq!(state.state, "locked");
    let message = state.message.unwrap();
    assert!(message.contains("could not delete everything"));
    assert!(message.contains("settings.json.new"), "{message}");
    assert!(base.data().is_err());
    // "Try again".
    fs::remove_dir(in_the_way).unwrap();
    assert_eq!(base.start().state, "ok");
    assert_eq!(totals(&base), (0, 0, 0, 0));
}

#[test]
fn only_copies_from_the_list_can_be_deleted() {
    let (home, base) = with_more_files();
    let before = home.files();
    let absolute = home.path("before-update-2026-12-01-090000.db");
    for name in [
        "zanto.db",
        "settings.json",
        "notes of mine.db",
        "../before-update-2026-12-01-090000.db",
        "./before-update-2026-12-01-090000.db",
        absolute.to_str().unwrap(),
        "",
    ] {
        assert!(delete_copy_named(&base.path, name).is_err(), "{name}");
    }
    // A link to somewhere else isn't a copy.
    let link = home.path("before-update-link.db");
    std::os::unix::fs::symlink(home.path("notes of mine.db"), &link).unwrap();
    assert!(delete_copy_named(&base.path, "before-update-link.db").is_err());
    fs::remove_file(link).unwrap();
    assert!(home.files() == before);

    delete_copy_named(&base.path, "zanto-damaged-2026-12-01-090000.db").unwrap();
    let mut left = before;
    left.retain(|name, _| !name.starts_with("zanto-damaged-"));
    assert!(home.files() == left);
}

#[test]
fn several_starts_at_once_restore_and_delete_once() {
    let home = prepared();
    let start_all = || {
        let bases: Vec<Base> = std::thread::scope(|s| {
            let starts: Vec<_> = (0..4).map(|_| s.spawn(|| home.start())).collect();
            starts.into_iter().map(|t| t.join().unwrap()).collect()
        });
        bases.iter().map(totals).collect::<Vec<_>>()
    };
    assert_eq!(start_all(), [BEFORE; 4]);
    home.only("before-restore-");

    let base = home.start();
    prepare_delete(&base, "delete", false, || Ok(())).unwrap();
    drop(base);
    assert_eq!(start_all(), [(0, 0, 0, 0); 4]);
}

#[test]
fn only_copies_zanto_made_are_listed() {
    let home = Home::new();
    for name in [
        "before-update-2026-12-27-140500.db",
        "before-restore-2026-12-27-140500.db",
        "before-delete-2026-12-27-140500.db",
        "zanto-before-finance-v2-2.db",
        "zanto-damaged-2026-12-27-140500.db-wal",
        "zanto-damaged-2026-12-27-140500.db",
        "before-update.part",
        "zanto.db",
        "before-lunch.db",
    ] {
        fs::write(home.path(name), "1234").unwrap();
    }
    let names = |copies: Vec<Copy>| {
        let mut names: Vec<_> = copies.into_iter().map(|c| c.name).collect();
        names.sort();
        names
    };
    let all = copies(&home.path("zanto.db"));
    assert!(all.iter().all(|c| c.bytes == 4));
    let good = [
        "before-delete-2026-12-27-140500.db",
        "before-restore-2026-12-27-140500.db",
        "before-update-2026-12-27-140500.db",
    ];
    assert_eq!(names(all)[..3], good);
    assert_eq!(names(copies(&home.path("zanto.db"))).len(), 5);
}

#[test]
fn only_copies_a_restore_accepts_are_offered() {
    let (home, base) = Home::with_data();
    let data = data_now(&base).unwrap();
    let good = keep_copy(&base, &data, "before-update").unwrap();
    let again = keep_copy(&base, &data, "before-update").unwrap();
    assert_ne!(good, again, "two in one second");
    let of_a_beta = Connection::open(&again).unwrap();
    of_a_beta
        .execute_batch("ALTER TABLE fin_transactions ADD amount REAL")
        .unwrap();
    drop(of_a_beta);
    fs::write(home.path("before-delete-x.db"), "broken").unwrap();
    let offered = for_restore(&base.path);
    assert_eq!(offered.len(), 1);
    assert_eq!(home.path(&offered[0].name), good);
}

#[test]
fn a_choice_that_was_never_confirmed_is_removed() {
    let (home, base) = Home::with_data();
    let file = home.path("mine.zantobackup");
    back_up(&base, &file).unwrap();
    inspect(&base, &file).unwrap();
    assert!(home.path(CHECKED).exists());
    drop(base);
    home.start();
    assert!(!home.path(CHECKED).exists());
}

/// Names and arguments as `ipc.ts` sends them.
#[test]
fn the_window_can_call_these_commands() {
    use tauri::test::{get_ipc_response, mock_builder, mock_context, noop_assets, INVOKE_KEY};
    let (home, base) = Home::with_data();
    keep_copy(&base, &data_now(&base).unwrap(), "before-update").unwrap();
    let name = copies(&base.path).remove(0).name;
    let app = crate::with_commands(mock_builder())
        .manage(base)
        .build(mock_context(noop_assets()))
        .unwrap();
    let window = tauri::WebviewWindowBuilder::new(&app, "main", Default::default())
        .build()
        .unwrap();
    let call = |cmd: &str, args: Value| -> Result<Value, Value> {
        let request = tauri::webview::InvokeRequest {
            cmd: cmd.into(),
            callback: tauri::ipc::CallbackFn(0),
            error: tauri::ipc::CallbackFn(1),
            url: "tauri://localhost".parse().unwrap(),
            body: args.into(),
            headers: Default::default(),
            invoke_key: INVOKE_KEY.to_string(),
        };
        get_ipc_response(&window, request).map(|a| a.deserialize().unwrap())
    };
    let list = call("list_copies", json!({})).unwrap();
    assert_eq!(list[0]["name"], json!(name));
    assert_eq!(
        call("delete_copy", json!({ "name": name })),
        Ok(json!(null))
    );
    assert_eq!(call("list_copies", json!({})), Ok(json!([])));
    assert_eq!(
        call("restore_backup", json!({"id": "7", "typed": "restore"})),
        Err(json!("Choose the backup again."))
    );
    assert_eq!(
        call("delete_everything", json!({"typed": "x", "keepCopy": true})),
        Err(json!("Type \"delete\" to go on."))
    );
    assert!(!home.path(DELETE).exists());
}
