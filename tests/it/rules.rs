use std::fs;

use serde_json::Value;

fn source() -> Vec<(String, String)> {
    let mut files: Vec<_> = fs::read_dir("src")
        .unwrap()
        .map(|entry| entry.unwrap().path())
        .filter(|path| path.extension().is_some_and(|extension| extension == "rs"))
        .map(|path| (path.display().to_string(), fs::read_to_string(&path).unwrap()))
        .collect();
    files.sort();
    files
}

fn none(marks: &[&str], why: &str, keep: impl Fn(&str) -> bool) {
    for (file, text) in source().iter().filter(|(file, _)| keep(file)) {
        for mark in marks {
            let found = text.lines().find(|line| line.contains(mark));
            assert_eq!(found, None, "{file}: {why}: {mark}");
        }
    }
}

#[test]
fn the_source_cannot_change_send_or_delete_mail_or_read_a_mail_body() {
    let paths = [
        "/messages/send",
        "/drafts",
        "/trash",
        "/modify",
        "batchModify",
        "batchDelete",
        "/import",
        "/insert",
        "/labels",
    ];
    none(&paths, "a Gmail write path", |_| true);
    none(&["\"full\"", "\"raw\"", "\"minimal\""], "a format that carries the mail body", |_| true);
    none(&[".post(", ".put(", ".patch(", ".delete("], "a request that is not a read", |file| {
        file.ends_with("gmail.rs")
    });
}

#[test]
fn the_source_has_no_comments_and_switches_no_check_off() {
    for (file, text) in source() {
        for line in text.lines() {
            let comment = line.match_indices("//").any(|(at, _)| !line[..at].ends_with(':'));
            assert!(!comment && !line.contains("/*"), "{file}: a comment: {line}");
        }
    }
    none(
        &["#[allow", "#![allow", "#[expect", "unsafe ", "todo!", "unimplemented!"],
        "a check switched off",
        |_| true,
    );
}

#[test]
fn the_source_stays_inside_its_budget() {
    let budget: Value = serde_json::from_str(&fs::read_to_string("budget.json").unwrap()).unwrap();
    let ceiling = |name: &str| budget[name].as_u64().unwrap() as usize;
    let sizes: Vec<usize> = source().iter().map(|(_, text)| text.lines().count()).collect();
    let manifest = fs::read_to_string("Cargo.toml").unwrap();
    let dependencies = manifest
        .split("[dependencies]")
        .nth(1)
        .unwrap()
        .split("\n[")
        .next()
        .unwrap()
        .lines()
        .filter(|line| line.contains('='))
        .count();
    let locked = fs::read_to_string("Cargo.lock").unwrap().matches("[[package]]").count();
    for (name, used) in [
        ("lines", sizes.iter().sum()),
        ("files", sizes.len()),
        ("largestFile", sizes.iter().copied().max().unwrap_or(0)),
        ("dependencies", dependencies),
        ("lockedCrates", locked),
    ] {
        println!("{name}: {used} of {}", ceiling(name));
        assert!(used <= ceiling(name), "{name}: {used} is over the budget of {}", ceiling(name));
    }
}
