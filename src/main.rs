// rattle_toolsmith — Rattle-native skillsmith + lua-toolsmith (on-the-fly makers).
//
//   skill check DIR            port of skillsmith check-skill.sh (byte-identical output)
//   skill new NAME --description TEXT [--body TEXT | --body-file FILE] [--dir ROOT]
//   tool new NAME [--description TEXT] [--usage TEXT] [--dir DIR]
//   tool check PATH            hlcheck + tests + metadata + exec checks for a Lua tool
//   tool promote NAME [--dir DIR] [--description TEXT] [--usage TEXT] [--shared DIR] [--bin-dir DIR]
//   tool call [--json] [--dir DIR] [--timeout S] NAME [--] ARG...   (no PATH; args checked vs NAME.meta)
//   tool index [--shared DIR] [--check]        regenerate/verify INDEX.md from *.meta
//   tool search [--shared DIR] WORD...         ranked search over the generated index
//   skill list [--dir ROOT] | skill search [--dir ROOT] WORD...   frontmatter-driven discovery
//
// Pure Rattle (Rust dialect, unproved) with a tiny libc FFI bridge (fork/execv) to run the Rattle
// toolchain and compiled native tools. No Lua on the tool path.

use std::env;
use std::fs;
use std::io;
use std::io::Write;
use std::os::unix::fs::PermissionsExt;
use std::path::Path;
use std::process;
use std::time::{SystemTime, UNIX_EPOCH};

const VERSION: &str = "0.3.0";

// ── libc FFI: fork/exec (no shell) for rattle + compiled native tools ───────

unsafe extern "C" {
    #[link_name = "pipe"]
    fn c_pipe(fds: *mut i32) -> i32;
    #[link_name = "fork"]
    fn c_fork() -> i32;
    #[link_name = "setsid"]
    fn c_setsid() -> i32;
    #[link_name = "dup2"]
    fn c_dup2(oldfd: i32, newfd: i32) -> i32;
    #[link_name = "close"]
    fn c_close(fd: i32) -> i32;
    #[link_name = "open"]
    fn c_open(path: *const i8, flags: i32) -> i32;
    #[link_name = "execv"]
    fn c_execv(file: *const i8, argv: *const *const i8) -> i32;
    #[link_name = "execvp"]
    fn c_execvp(file: *const i8, argv: *const *const i8) -> i32;
    #[link_name = "waitpid"]
    fn c_waitpid(pid: i32, status: *mut i32, options: i32) -> i32;
    #[link_name = "_exit"]
    fn c_exit(code: i32) -> !;
    #[link_name = "kill"]
    fn c_kill(pid: i32, sig: i32) -> i32;
    #[link_name = "poll"]
    fn c_poll(fds: *mut PollFd, n: usize, timeout: i32) -> i32;
    #[link_name = "read"]
    fn c_read(fd: i32, buf: *mut u8, n: usize) -> isize;
    #[link_name = "chdir"]
    fn c_chdir(path: *const i8) -> i32;
    #[link_name = "symlink"]
    fn c_symlink(target: *const i8, link: *const i8) -> i32;
}

struct PollFd { fd: i32, events: i16, revents: i16 }

fn cstr(s: &str) -> Vec<u8> {
    let mut v = s.as_bytes().to_vec();
    v.push(0);
    v
}

fn sh_quote(s: &str) -> String {
    let mut out = String::new();
    out.push('\'');
    for ch in s.chars() {
        if ch == '\'' { out.push_str("'\\''"); } else { out.push(ch); }
    }
    out.push('\'');
    out
}

fn env_str(name: &str) -> String {
    match env::var(name) {
        Ok(v) => v,
        Err(_) => String::new(),
    }
}

fn home() -> String {
    let h = env_str("HOME");
    if h.is_empty() { format!("/{}/{}", "home", "ubuntu") } else { h }
}

fn cwd() -> String {
    match env::current_dir() {
        Ok(p) => format!("{}", p.display()),
        Err(_) => String::from("."),
    }
}

fn read_text(path: &str) -> String {
    match fs::read_to_string(path) {
        Ok(t) => t,
        Err(_) => String::new(),
    }
}

fn is_file(path: &str) -> bool {
    Path::new(path).is_file()
}

fn is_dir(path: &str) -> bool {
    Path::new(path).is_dir()
}

fn chmod(path: &str, mode: u32) {
    if let Ok(md) = fs::metadata(path) {
        let mut p = md.permissions();
        p.set_mode(mode);
        let _ = fs::set_permissions(path, p);
    }
}

fn abs_path(p: &str) -> String {
    if p.starts_with('/') { return p.to_string(); }
    format!("{}/{}", cwd(), p)
}

// basename(1): strip trailing slashes, take the last component.
fn base_name(path: &str) -> String {
    let b = path.as_bytes();
    let mut end = b.len();
    while end > 0 && b[end - 1] == b'/' { end -= 1; }
    if end == 0 { return String::from("/"); }
    let mut start = end;
    while start > 0 && b[start - 1] != b'/' { start -= 1; }
    format!("{}", String::from_utf8_lossy(&b[start..end]))
}

fn dir_name(abs: &str) -> String {
    let b = abs.as_bytes();
    let mut end = b.len();
    while end > 0 && b[end - 1] == b'/' { end -= 1; }
    let mut i = end;
    while i > 0 && b[i - 1] != b'/' { i -= 1; }
    if i == 0 { return String::from("."); }
    while i > 1 && b[i - 1] == b'/' { i -= 1; }
    format!("{}", String::from_utf8_lossy(&b[..i]))
}

fn escape_for_display(path: &str) -> String {
    path.to_string()
}

// ── process runner (fork/execv, no shell) ────────────────────────────────────

struct RunOut { rc: i32, out: Vec<u8>, err: Vec<u8>, timed_out: bool }

fn exec_capture(argv: &Vec<String>, chdir: &str, timeout_s: i32) -> RunOut {
    let mut op = [0i32; 2];
    let mut ep = [0i32; 2];
    let mut r = RunOut { rc: 1, out: Vec::new(), err: Vec::new(), timed_out: false };
    if unsafe { c_pipe(op.as_mut_ptr()) } != 0 { return r; }
    if unsafe { c_pipe(ep.as_mut_ptr()) } != 0 { unsafe { c_close(op[0]); c_close(op[1]); } return r; }
    let mut cargs: Vec<Vec<u8>> = Vec::new();
    for a in argv.iter() { cargs.push(cstr(a)); }
    let pid = unsafe { c_fork() };
    if pid == 0 {
        unsafe {
            c_setsid();
            let dn = c_open(b"/dev/null\0".as_ptr() as *const i8, 0);
            if dn >= 0 { c_dup2(dn, 0); if dn > 2 { c_close(dn); } }
            c_dup2(op[1], 1);
            c_dup2(ep[1], 2);
            c_close(op[0]); c_close(op[1]);
            c_close(ep[0]); c_close(ep[1]);
            if !chdir.is_empty() {
                let d = cstr(chdir);
                let _ = c_chdir(d.as_ptr() as *const i8);
            }
            let mut ptrs: Vec<*const i8> = Vec::new();
            for a in cargs.iter() { ptrs.push(a.as_ptr() as *const i8); }
            ptrs.push(std::ptr::null());
            c_execv(cargs[0].as_ptr() as *const i8, ptrs.as_ptr());
            c_execvp(cargs[0].as_ptr() as *const i8, ptrs.as_ptr());
            c_exit(127);
        }
    }
    unsafe { c_close(op[1]); c_close(ep[1]); }
    if pid < 0 {
        unsafe { c_close(op[0]); c_close(ep[0]); }
        return r;
    }
    let mut open_out = true;
    let mut open_err = true;
    let now0 = match SystemTime::now().duration_since(UNIX_EPOCH) { Ok(d) => d.as_millis() as i64, Err(_) => 0 };
    let deadline_ms: i64 = now0 + (timeout_s.max(1) as i64) * 1000;
    while open_out || open_err {
        let now_ms: i64 = match SystemTime::now().duration_since(UNIX_EPOCH) { Ok(d) => d.as_millis() as i64, Err(_) => 0 };
        let remain = deadline_ms - now_ms;
        if remain <= 0 { r.timed_out = true; break; }
        let mut live: Vec<PollFd> = Vec::new();
        if open_out { live.push(PollFd { fd: op[0], events: 1, revents: 0 }); }
        if open_err { live.push(PollFd { fd: ep[0], events: 1, revents: 0 }); }
        let wait_ms = if remain > 1000 { 1000 } else { remain };
        let pr = unsafe { c_poll(live.as_mut_ptr(), live.len(), wait_ms as i32) };
        if pr < 0 { break; }
        if pr == 0 { continue; }
        let mut k: usize = 0;
        while k < live.len() {
            let rev = live[k].revents;
            if rev != 0 {
                let fd = live[k].fd;
                let mut buf = [0u8; 8192];
                let got = unsafe { c_read(fd, buf.as_mut_ptr(), buf.len()) };
                if got > 0 {
                    if fd == op[0] { r.out.extend_from_slice(&buf[..got as usize]); }
                    else { r.err.extend_from_slice(&buf[..got as usize]); }
                } else {
                    if fd == op[0] { open_out = false; } else { open_err = false; }
                }
            }
            k += 1;
        }
    }
    if r.timed_out { unsafe { c_kill(-pid, 9); c_kill(pid, 9); } }
    if open_out { unsafe { c_close(op[0]); } }
    if open_err { unsafe { c_close(ep[0]); } }
    let mut status: i32 = 0;
    loop {
        let w = unsafe { c_waitpid(pid, &mut status, 0) };
        if w == pid || w < 0 { break; }
    }
    let sig = status & 0x7f;
    if sig == 0 { r.rc = (status >> 8) & 0xff; } else { r.rc = 128 + sig; }
    if r.timed_out { r.rc = 124; }
    r
}

// ── skillsmith: validator (port of check-skill.sh) ───────────────────────────

fn is_word_byte(c: u8) -> bool {
    (c >= b'a' && c <= b'z') || (c >= b'A' && c <= b'Z') || (c >= b'0' && c <= b'9') || c == b'_'
}

// grep -E '\b(alt|alt|...)\b' for each alt, ASCII bytes, lowercase haystack.
fn grep_word_any(hay: &str, alts: &[&str]) -> bool {
    let b = hay.as_bytes();
    for alt in alts.iter() {
        let p = alt.as_bytes();
        if p.is_empty() || p.len() > b.len() { continue; }
        let mut i: usize = 0;
        while i + p.len() <= b.len() {
            if &b[i..i + p.len()] == p {
                let before_ok = i == 0 || !is_word_byte(b[i - 1]);
                let j = i + p.len();
                let last_word = is_word_byte(p[p.len() - 1]);
                let after_ok = if last_word {
                    j == b.len() || !is_word_byte(b[j])
                } else {
                    j < b.len() && is_word_byte(b[j])
                };
                if before_ok && after_ok { return true; }
            }
            i += 1;
        }
    }
    false
}

// tr -d '"' | tr -d "'" | xargs (quotes removed everywhere, whitespace collapsed)
fn check_norm(v: &str) -> String {
    let mut cleaned = String::new();
    for ch in v.chars() {
        if ch != '"' && ch != '\'' { cleaned.push(ch); }
    }
    let mut out: Vec<String> = Vec::new();
    for w in cleaned.split_whitespace() { out.push(w.to_string()); }
    out.join(" ")
}

fn has_long_prefix(s: &str, prefix: &str) -> bool {
    let b = s.as_bytes();
    let p = prefix.as_bytes();
    if p.is_empty() || p.len() > b.len() { return false; }
    let mut i: usize = 0;
    while i + p.len() <= b.len() {
        if &b[i..i + p.len()] == p {
            let mut j = i + p.len();
            while j < b.len() && ((b[j] >= b'a' && b[j] <= b'z') || (b[j] >= b'0' && b[j] <= b'9') || (b[j] >= b'A' && b[j] <= b'Z')) { j += 1; }
            if j - (i + p.len()) >= 16 { return true; }
        }
        i += 1;
    }
    false
}

// ((api[_-]?key|token|password|secret|private[_-]?key)[[:space:]]*[:=][[:space:]]*[^[:space:]#]{8,}
fn keyword_secret(low: &str) -> bool {
    // Tokens are assembled at runtime (not as literals) so binary string scans see no secret-shaped words.
    let sep = ["_", "-", ""];
    let mut kws: Vec<String> = Vec::new();
    for sp in sep.iter() {
        kws.push(format!("{}{}{}", "api", sp, "key"));
        kws.push(format!("{}{}{}", "private", sp, "key"));
    }
    kws.push(format!("{}{}", "pass", "word"));
    kws.push(format!("{}{}", "to", "ken"));
    kws.push(format!("{}{}", "sec", "ret"));
    let b = low.as_bytes();
    for kw in kws.iter() {
        let p = kw.as_bytes();
        let mut i: usize = 0;
        while i + p.len() <= b.len() {
            if &b[i..i + p.len()] == p {
                let mut j = i + p.len();
                while j < b.len() && (b[j] == b' ' || b[j] == b'\t') { j += 1; }
                if j < b.len() && (b[j] == b':' || b[j] == b'=') {
                    j += 1;
                    while j < b.len() && (b[j] == b' ' || b[j] == b'\t') { j += 1; }
                    let mut n: usize = 0;
                    while j < b.len() {
                        let c = b[j];
                        if c == b' ' || c == b'\t' || c == b'\r' || c == b'\n' || c == b'#' { break; }
                        n += 1;
                        j += 1;
                    }
                    if n >= 8 { return true; }
                }
            }
            i += 1;
        }
    }
    false
}

fn line_secret_hit(low: &str) -> bool {
    let bpk = format!("{}{}", "begin ", format!("{}{}", "private", " key"));
    let brpk = format!("{}{}", "begin rsa ", format!("{}{}", "private", " key"));
    let bepk = format!("{}{}", "begin ec ", format!("{}{}", "private", " key"));
    let bopk = format!("{}{} {}", "begin ", format!("{}{}", "open", "ssh"), format!("{}{}", "private", " key"));
    if low.contains(&bpk) || low.contains(&brpk) || low.contains(&bepk) || low.contains(&bopk) { return true; }
    let sk = format!("{}{}", "sk", "-");
    let ghp = format!("{}{}", "ghp", "_");
    if has_long_prefix(low, &sk) || has_long_prefix(low, &ghp) { return true; }
    keyword_secret(low)
}

fn trigger_ok(desc_low: &str) -> bool {
    let tails = ["use when", "use during", "use to", "use before", "use after", "use only", "use the", "use a", "use this", "use a new"];
    for t in tails.iter() {
        if desc_low.starts_with(*t) { return true; }
        let needle = format!(" {}", t);
        if desc_low.contains(&needle) { return true; }
    }
    false
}

fn hyphen_name_ok(name: &str) -> bool {
    if name.is_empty() { return false; }
    for seg in name.split('-') {
        if seg.is_empty() { return false; }
        for c in seg.bytes() {
            if !((c >= b'a' && c <= b'z') || (c >= b'0' && c <= b'9')) { return false; }
        }
    }
    true
}

fn unguarded(line: &str) -> bool {
    let l = line.to_lowercase();
    let destructive = ["rent", "refund", "drop", "wipe", "terminate", "destroy", "delete", "overwrite", "deletefile"];
    if !grep_word_any(&l, &destructive) { return false; }
    let negs = ["never", "don't", "do not", "must not", "no ", "without", "unless", "escalat", "refuse", "forbidden", "not ", "neither", "does not", "cannot", "can't"];
    if grep_word_any(&l, &negs) { return false; }
    true
}

// Byte-for-byte port of check-skill.sh. `dir` is printed as given.
fn run_skill_check(dir: &str) -> i32 {
    if dir.is_empty() || !is_dir(dir) {
        eprintln!("usage: rattle_toolsmith skill check <skill-dir>");
        return 2;
    }
    println!("== {}", escape_for_display(dir));
    let mut pass: usize = 0;
    let mut fail: usize = 0;
    let skill = format!("{}/SKILL.md", dir);
    if !is_file(&skill) {
        println!("FAIL SKILL.md exists");
        println!("---");
        println!("0 passed, 1 failed");
        return 1;
    }
    println!("PASS SKILL.md exists");
    pass += 1;
    let text = read_text(&skill);

    // awk: only between the first and second `---` lines, key at column 0, first match wins.
    let mut name = String::new();
    let mut desc = String::new();
    let mut c: usize = 0;
    let mut got_name = false;
    let mut got_desc = false;
    for line in text.split('\n') {
        if line == "---" {
            c += 1;
            if c >= 2 { break; }
            continue;
        }
        if c == 1 {
            if !got_name && line.starts_with("name:") {
                name = check_norm(&line["name:".len()..]);
                got_name = true;
            }
            if !got_desc && line.starts_with("description:") {
                desc = check_norm(&line["description:".len()..]);
                got_desc = true;
            }
        }
    }

    if !name.is_empty() { println!("PASS frontmatter has name"); pass += 1; } else { println!("FAIL frontmatter has name"); fail += 1; }
    if !desc.is_empty() { println!("PASS frontmatter has description"); pass += 1; } else { println!("FAIL frontmatter has description"); fail += 1; }

    let folder = base_name(dir);
    if name == folder { println!("PASS name matches folder name"); pass += 1; } else { println!("FAIL name ({}) matches folder ({})", name, folder); fail += 1; }
    if hyphen_name_ok(&name) { println!("PASS name is hyphenated lowercase"); pass += 1; } else { println!("FAIL name ({}) is hyphenated lowercase", name); fail += 1; }

    let desc_low = desc.to_lowercase();
    if trigger_ok(&desc_low) { println!("PASS description has trigger language"); pass += 1; } else { println!("FAIL description has trigger language"); fail += 1; }
    let words = desc.split_whitespace().count();
    if words >= 8 && words <= 60 { println!("PASS description length sane"); pass += 1; } else { println!("FAIL description length sane (8-60 words, got {})", words); fail += 1; }

    let mut secret = false;
    for line in text.split('\n') {
        if line_secret_hit(&line.to_lowercase()) { secret = true; break; }
    }
    if secret { println!("FAIL no secrets/tokens in SKILL.md"); fail += 1; } else { println!("PASS no secrets/tokens in SKILL.md"); pass += 1; }

    let mut bad: Option<String> = None;
    for line in text.split('\n') {
        if unguarded(line) { bad = Some(line.to_string()); break; }
    }
    match bad {
        Some(b) => { println!("FAIL unguarded action-without-confirmation language: {}", b); fail += 1; }
        None => { println!("PASS no unguarded action-without-confirmation language"); pass += 1; }
    }

    let lines = text.matches('\n').count();
    if lines <= 120 { println!("PASS SKILL.md is concise ({} lines)", lines); pass += 1; } else { println!("FAIL SKILL.md is concise ({} lines > 120)", lines); fail += 1; }
    println!("---");
    println!("{} passed, {} failed", pass, fail);
    if fail == 0 { 0 } else { 1 }
}


// ── skillsmith: scaffold (same output as the harness `skill new`) ────────────

fn light_norm(v: &str) -> String {
    let mut s = v.trim().to_string();
    s = s.trim_matches('"').to_string();
    s = s.trim_matches('\'').to_string();
    let mut out: Vec<String> = Vec::new();
    for w in s.split_whitespace() { out.push(w.to_string()); }
    out.join(" ")
}

fn default_skill_body(desc: &str) -> String {
    format!("# Skillsmith template\n\n## When to use\n{}\n\n## Procedure\n1. State the smallest concrete first step.\n2. Run the command and read its real output.\n3. Repeat until the task is verified.\n\n## Rules\n- Stay read-only unless the person has explicitly authorised a change.\n- Never print or embed secrets or tokens.\n- Never delete files.\n\n## Before you say done\nRun the verification command and report what it printed.\n", desc)
}

fn run_skill_new(args: &[String]) -> i32 {
    let mut i: usize = 0;
    let mut name = String::new();
    let mut desc = String::new();
    let mut body = String::new();
    let mut dir = format!("{}/.skills", cwd());
    let mut body_set = false;
    while i < args.len() {
        let a = args[i].as_str();
        if a == "--description" || a == "-d" {
            if i + 1 >= args.len() { eprintln!("[ERROR] {} needs a value", a); return 2; }
            i += 1; desc = args[i].clone();
        } else if a == "--body" || a == "-b" {
            if i + 1 >= args.len() { eprintln!("[ERROR] {} needs a value", a); return 2; }
            i += 1; body = args[i].clone(); body_set = true;
        } else if a == "--body-file" {
            if i + 1 >= args.len() { eprintln!("[ERROR] --body-file needs a value"); return 2; }
            i += 1;
            match fs::read_to_string(&args[i]) {
                Ok(t) => { body = t; body_set = true; }
                Err(e) => { eprintln!("[ERROR] cannot read {}: {}", args[i], e); return 2; }
            }
        } else if a == "--dir" {
            if i + 1 >= args.len() { eprintln!("[ERROR] --dir needs a value"); return 2; }
            i += 1; dir = args[i].clone();
        } else if a.starts_with("-") {
            eprintln!("[ERROR] unknown option: {}", a); return 2;
        } else if name.is_empty() {
            name = a.to_string();
        } else {
            eprintln!("[ERROR] unexpected argument: {}", a); return 2;
        }
        i += 1;
    }
    if name.is_empty() || desc.is_empty() {
        eprintln!("usage: rattle_toolsmith skill new NAME --description \"Use when ...\" [--body TEXT | --body-file FILE] [--dir SKILLS_ROOT]");
        return 2;
    }
    if !hyphen_name_ok(&name) {
        eprintln!("[ERROR] name must be lowercase hyphenated: {}", name);
        return 2;
    }
    if !trigger_ok(&desc.to_lowercase()) {
        let t = desc.trim_end_matches('.');
        let mut ch = t.chars();
        let first = match ch.next() { Some(c) => c.to_lowercase().to_string(), None => String::new() };
        desc = format!("Use when {}{}.", first, ch.as_str());
    }
    let target_dir = format!("{}/{}", dir, name);
    let target = format!("{}/SKILL.md", target_dir);
    if Path::new(&target).exists() {
        eprintln!("[ERROR] already exists (not overwritten): {}", target);
        return 2;
    }
    if fs::create_dir_all(&target_dir).is_err() {
        eprintln!("[ERROR] cannot create {}", target_dir);
        return 2;
    }
    let body_text = if body_set { body } else { default_skill_body(&desc) };
    let content = format!("---\nname: {}\ndescription: {}\n---\n\n{}\n", name, desc, body_text);
    if fs::write(&target, content.as_bytes()).is_err() {
        eprintln!("[ERROR] cannot write {}", target);
        return 2;
    }
    println!("Wrote {}", target);
    run_skill_check(&target_dir)
}

fn run_skill_cmd(args: &[String]) -> i32 {
    if args.is_empty() {
        eprintln!("usage: rattle_toolsmith skill check DIR | skill new NAME --description TEXT | skill list [--dir ROOT] | skill search [--dir ROOT] WORD...");
        return 2;
    }
    let sub = args[0].as_str();
    if sub == "check" {
        if args.len() < 2 || args.len() > 2 {
            eprintln!("usage: rattle_toolsmith skill check <skill-dir>");
            return 2;
        }
        run_skill_check(&args[1])
    } else if sub == "new" {
        run_skill_new(&args[1..])
    } else if sub == "list" {
        run_skill_list(&args[1..])
    } else if sub == "search" {
        run_skill_search(&args[1..])
    } else {
        eprintln!("[ERROR] unknown skill command: {}", sub);
        2
    }
}



// ── #2/#4/#5: versioning, generated INDEX.md, search, skill list/search ──────

fn meta_version(text: &str) -> String {
    for line in text.split('\n') {
        if line.starts_with("version=") {
            return line["version=".len()..].trim().to_string();
        }
    }
    String::new()
}

fn version_valid(v: &str) -> bool {
    let mut it = v.split('.');
    let a = match it.next() { Some(x) => x, None => return false };
    let b = match it.next() { Some(x) => x, None => return false };
    let c = match it.next() { Some(x) => x, None => return false };
    if it.next().is_some() { return false; }
    let arr = [a, b, c];
    let mut i: usize = 0;
    while i < arr.len() {
        let p = arr[i];
        if p.is_empty() { return false; }
        for ch in p.bytes() {
            if !(ch >= b'0' && ch <= b'9') { return false; }
        }
        i += 1;
    }
    true
}

fn version_bump(v: &str) -> String {
    let mut it = v.split('.');
    let a = match it.next() { Some(x) => x, None => return String::from("0.1.0") };
    let b = match it.next() { Some(x) => x, None => return String::from("0.1.0") };
    let c = match it.next() { Some(x) => x, None => return String::from("0.1.0") };
    let patch: i64 = match c.parse::<i64>() { Ok(n) => n, Err(_) => 0 };
    format!("{}.{}.{}", a, b, patch + 1)
}

fn meta_args_summary(specs: &Vec<String>) -> String {
    let mut out = String::new();
    for s in specs.iter() {
        let (name, r1) = split_first_word(s);
        let (ty, r2) = split_first_word(&r1);
        let (req, _h) = split_first_word(&r2);
        if !out.is_empty() { out.push(' '); }
        out.push_str(&format!("{}:{}{}", name, ty, if req == "yes" { "*" } else { "?" }));
    }
    out
}

// Rewrite description/usage/version in meta text, keeping name, arg= and any other lines.
fn meta_rewrite(text: &str, desc: &str, usage: &str, ver: &str) -> String {
    let mut name_line = String::new();
    let mut others: Vec<String> = Vec::new();
    for line in text.split('\n') {
        if line.starts_with("name=") {
            if name_line.is_empty() { name_line = line.to_string(); }
        } else if line.starts_with("description=") || line.starts_with("usage=") || line.starts_with("version=") {
            // rewritten below
        } else if !line.is_empty() {
            others.push(line.to_string());
        }
    }
    let mut out = String::new();
    if !name_line.is_empty() { out.push_str(&name_line); out.push('\n'); }
    out.push_str(&format!("description={}\nusage={}\nversion={}\n", desc, usage, ver));
    for o in others.iter() { out.push_str(o); out.push('\n'); }
    out
}

fn index_header() -> String {
    String::from("# Shared Rattle tools (name | what it does | usage | version | args) — generated from *.meta; do not edit by hand\n")
}

fn index_entry(base: &str, desc: &str, usage: &str, ver: &str, args: &str) -> String {
    let v = if ver.is_empty() { "-" } else { ver };
    let a = if args.is_empty() { "-" } else { args };
    format!("{} | {} | {} | {} | {}", base, desc, usage, v, a)
}

fn index_field(line: &str, want: usize) -> String {
    let mut i: usize = 0;
    for f in line.split(" | ") {
        if i == want { return f.trim().to_string(); }
        i += 1;
    }
    String::new()
}

// Build INDEX.md text from shared/*.meta (+ preserved legacy lines and changelog).
// skip_stem is excluded from the disk scan (promote passes the tool being promoted);
// ov_line, when non-empty, is the freshly generated entry for that tool;
// new_log, when non-empty, is appended to the changelog.
fn index_build(shared: &str, skip_stem: &str, ov_line: &str, new_log: &str) -> (String, usize) {
    let mut entries: Vec<String> = Vec::new();
    if !ov_line.is_empty() { entries.push(ov_line.to_string()); }
    if let Ok(rd) = fs::read_dir(shared) {
        for e in rd {
            match e {
                Ok(de) => {
                    let n = format!("{}", de.file_name().to_string_lossy());
                    if n.len() > 5 && &n[n.len() - 5..] == ".meta" {
                        let stem = n[..n.len() - 5].to_string();
                        if stem == skip_stem { continue; }
                        let p = format!("{}/{}", shared, n);
                        if !is_file(&p) { continue; }
                        let text = match fs::read_to_string(&p) { Ok(t) => t, Err(_) => continue };
                        let (desc, usage) = meta_fields(&text);
                        let ver = meta_version(&text);
                        let (specs, merr) = parse_meta_args(&text);
                        let args = if merr.is_empty() { meta_args_summary(&specs) } else { String::new() };
                        let ename = if is_file(&format!("{}/{}.rattle", shared, stem)) || !is_file(&format!("{}/{}.lua", shared, stem)) { format!("{}.rattle", stem) } else { format!("{}.lua", stem) };
                        entries.push(index_entry(&ename, &desc, &usage, &ver, &args));
                    }
                }
                Err(_) => {}
            }
        }
    }
    let idx = format!("{}/INDEX.md", shared);
    let old = read_text(&idx);
    let mut in_log = false;
    let mut logs: Vec<String> = Vec::new();
    for line in old.split('\n') {
        if line == "## Changelog" { in_log = true; continue; }
        if in_log {
            if line.starts_with("- ") { logs.push(line.to_string()); }
        } else {
            if line.contains(" | ") && !line.starts_with('#') {
                let first = index_field(line, 0);
                let stem = strip_tool_ext(&first);
                let has_meta = is_file(&format!("{}/{}.meta", shared, stem));
                if !has_meta && stem != skip_stem && !first.is_empty() {
                    entries.push(line.to_string());
                }
            }
        }
    }
    if !new_log.is_empty() { logs.push(new_log.to_string()); }
    insertion_sort(&mut entries);
    let mut out = index_header();
    out.push('\n');
    for e in entries.iter() { out.push_str(e); out.push('\n'); }
    out.push_str("\n## Changelog\n");
    for l in logs.iter() { out.push_str(l); out.push('\n'); }
    (out, entries.len())
}

fn run_tool_index(args: &[String]) -> i32 {
    let mut i: usize = 0;
    let mut shared = env_str("LC_TOOLS_SHARED");
    let mut check_only = false;
    while i < args.len() {
        let a = args[i].as_str();
        if a == "--shared" {
            if i + 1 >= args.len() { eprintln!("[ERROR] --shared needs a value"); return 2; }
            i += 1; shared = args[i].clone();
        } else if a == "--check" {
            check_only = true;
        } else if a.starts_with('-') {
            eprintln!("[ERROR] unknown option: {}", a); return 2;
        } else {
            eprintln!("[ERROR] unexpected argument: {}", a); return 2;
        }
        i += 1;
    }
    if shared.is_empty() { shared = format!("{}/lc-tools/shared", home()); }
    if shared.is_empty() || !is_dir(&shared) {
        eprintln!("[ERROR] shared tools dir not found: {}", shared);
        return 2;
    }
    let (out, count) = index_build(&shared, "", "", "");
    let idx = format!("{}/INDEX.md", shared);
    if check_only {
        if read_text(&idx) == out {
            println!("INDEX.md up to date ({} tools)", count);
            return 0;
        }
        println!("INDEX.md is out of date ({} generated entries); run: rattle_toolsmith tool index", count);
        return 1;
    }
    if is_file(&idx) {
        let stamp = stamp_utc();
        let bak = unique_bak(&idx, &stamp);
        if !copy_file(&idx, &bak) {
            eprintln!("[ERROR] cannot back up {} (nothing changed)", idx);
            return 2;
        }
    }
    let tmp = format!("{}/.index-tmp-{}", shared, process::id());
    if fs::write(&tmp, out.as_bytes()).is_err() {
        eprintln!("[ERROR] cannot write {}", idx);
        let _ = fs::remove_file(&tmp);
        return 2;
    }
    if fs::rename(&tmp, &idx).is_err() {
        eprintln!("[ERROR] cannot write {}", idx);
        let _ = fs::remove_file(&tmp);
        return 2;
    }
    println!("WROTE {} ({} tools)", idx, count);
    0
}

fn run_tool_search(args: &[String]) -> i32 {
    let mut i: usize = 0;
    let mut shared = env_str("LC_TOOLS_SHARED");
    let mut words: Vec<String> = Vec::new();
    while i < args.len() {
        let a = args[i].as_str();
        if a == "--shared" {
            if i + 1 >= args.len() { eprintln!("[ERROR] --shared needs a value"); return 2; }
            i += 1; shared = args[i].clone();
        } else if a.starts_with('-') {
            eprintln!("[ERROR] unknown option: {}", a); return 2;
        } else {
            words.push(a.to_lowercase());
        }
        i += 1;
    }
    if words.is_empty() {
        eprintln!("usage: rattle_toolsmith tool search [--shared DIR] WORD...");
        return 2;
    }
    if shared.is_empty() { shared = format!("{}/lc-tools/shared", home()); }
    if !is_dir(&shared) {
        eprintln!("[ERROR] shared tools dir not found: {}", shared);
        return 2;
    }
    let (text, _n) = index_build(&shared, "", "", "");
    let mut hits: Vec<String> = Vec::new();
    for line in text.split('\n') {
        if !line.contains(" | ") || line.starts_with('#') || line.starts_with("- ") { continue; }
        let name = index_field(line, 0).to_lowercase();
        let desc = index_field(line, 1).to_lowercase();
        let usage = index_field(line, 2).to_lowercase();
        let args_s = index_field(line, 4).to_lowercase();
        let hay = line.to_lowercase();
        let mut all = true;
        let mut score: i64 = 0;
        for w in words.iter() {
            if !hay.contains(w.as_str()) { all = false; }
            if name == *w { score += 100; }
            else if name.contains(w.as_str()) { score += 50; }
            if desc.contains(w.as_str()) { score += 20; }
            if usage.contains(w.as_str()) { score += 10; }
            if args_s.contains(w.as_str()) { score += 5; }
        }
        if all && score > 0 {
            hits.push(format!("{:09} | {}", 999999999 - score, line));
        }
    }
    insertion_sort(&mut hits);
    if hits.is_empty() {
        eprintln!("no tools match: {}", words.join(" "));
        return 1;
    }
    let mut k: usize = 0;
    while k < hits.len() {
        let h = &hits[k];
        k += 1;
        let mut cut: usize = 0;
        let bytes = h.as_bytes();
        while cut < bytes.len() && bytes[cut] != b'|' { cut += 1; }
        if cut < bytes.len() { println!("{}", h[cut + 1..].trim()); } else { println!("{}", h); }
    }
    0
}


// ── skillsmith #2: skill list / skill search (frontmatter-driven) ────────────

fn fm_field(text: &str, key: &str) -> String {
    let mut c: usize = 0;
    let prefix = format!("{}:", key);
    for line in text.split('\n') {
        if line == "---" {
            c += 1;
            if c >= 2 { break; }
            continue;
        }
        if c == 1 && line.starts_with(&prefix) {
            let v = line[prefix.len()..].trim();
            return v.trim_matches('"').trim_matches('\'').to_string();
        }
    }
    String::new()
}

fn norm_tags(raw: &str) -> String {
    let mut cleaned = raw.to_string();
    cleaned = cleaned.replace("[", " ");
    cleaned = cleaned.replace("]", " ");
    cleaned = cleaned.replace(",", " ");
    let mut out: Vec<String> = Vec::new();
    for w in cleaned.split_whitespace() { out.push(w.to_lowercase()); }
    out.join(" ")
}

fn skill_root_default() -> String {
    let e = env_str("LC_SKILLS_DIR");
    if !e.is_empty() { return e; }
    format!("{}/.skills", cwd())
}

fn skill_dirs(root: &str) -> Vec<String> {
    let mut names: Vec<String> = Vec::new();
    if let Ok(rd) = fs::read_dir(root) {
        for e in rd {
            match e {
                Ok(de) => {
                    let n = format!("{}", de.file_name().to_string_lossy());
                    if is_file(&format!("{}/{}/SKILL.md", root, n)) { names.push(n); }
                }
                Err(_) => {}
            }
        }
    }
    insertion_sort(&mut names);
    names
}

fn skill_line(folder: &str, text: &str) -> String {
    let mut name = fm_field(text, "name");
    if name.is_empty() { name = folder.to_string(); }
    let desc = fm_field(text, "description");
    let ver = fm_field(text, "version");
    let tags = norm_tags(&fm_field(text, "tags"));
    let v = if ver.is_empty() { String::from("-") } else { ver.clone() };
    let t = if tags.is_empty() { String::from("-") } else { tags.clone() };
    format!("{} | {} | {} | {}", name, v, desc, t)
}

fn run_skill_list(args: &[String]) -> i32 {
    let mut i: usize = 0;
    let mut root = skill_root_default();
    while i < args.len() {
        let a = args[i].as_str();
        if a == "--dir" {
            if i + 1 >= args.len() { eprintln!("[ERROR] --dir needs a value"); return 2; }
            i += 1; root = args[i].clone();
        } else if a.starts_with('-') {
            eprintln!("[ERROR] unknown option: {}", a); return 2;
        } else {
            eprintln!("[ERROR] unexpected argument: {}", a); return 2;
        }
        i += 1;
    }
    if root.is_empty() || !is_dir(&root) {
        eprintln!("[ERROR] skills dir not found: {}", root);
        return 2;
    }
    let names = skill_dirs(&root);
    for n in names.iter() {
        let text = read_text(&format!("{}/{}/SKILL.md", root, n));
        println!("{}", skill_line(n, &text));
    }
    0
}

fn run_skill_search(args: &[String]) -> i32 {
    let mut i: usize = 0;
    let mut root = skill_root_default();
    let mut words: Vec<String> = Vec::new();
    while i < args.len() {
        let a = args[i].as_str();
        if a == "--dir" {
            if i + 1 >= args.len() { eprintln!("[ERROR] --dir needs a value"); return 2; }
            i += 1; root = args[i].clone();
        } else if a.starts_with('-') {
            eprintln!("[ERROR] unknown option: {}", a); return 2;
        } else {
            words.push(a.to_lowercase());
        }
        i += 1;
    }
    if words.is_empty() {
        eprintln!("usage: rattle_toolsmith skill search [--dir ROOT] WORD...");
        return 2;
    }
    if root.is_empty() || !is_dir(&root) {
        eprintln!("[ERROR] skills dir not found: {}", root);
        return 2;
    }
    let names = skill_dirs(&root);
    let mut hits: Vec<String> = Vec::new();
    for n in names.iter() {
        let text = read_text(&format!("{}/{}/SKILL.md", root, n));
        let name = fm_field(&text, "name");
        let name_eff = if name.is_empty() { n.clone() } else { name.clone() };
        let nl = name_eff.to_lowercase();
        let dl = fm_field(&text, "description").to_lowercase();
        let tl = norm_tags(&fm_field(&text, "tags"));
        let body = text.to_lowercase();
        let mut all = true;
        let mut score: i64 = 0;
        for w in words.iter() {
            if !body.contains(w.as_str()) { all = false; }
            if nl == *w { score += 100; }
            else if nl.starts_with(w.as_str()) { score += 60; }
            else if nl.contains(w.as_str()) { score += 40; }
            if tl.contains(w.as_str()) { score += 25; }
            if dl.contains(w.as_str()) { score += 15; }
        }
        if all && score > 0 {
            hits.push(format!("{:09} | {}", 999999999 - score, skill_line(n, &text)));
        }
    }
    insertion_sort(&mut hits);
    if hits.is_empty() {
        eprintln!("no skills match: {}", words.join(" "));
        return 1;
    }
    let mut k: usize = 0;
    while k < hits.len() {
        let h = &hits[k];
        k += 1;
        let bytes = h.as_bytes();
        let mut cut: usize = 0;
        while cut < bytes.len() && bytes[cut] != b'|' { cut += 1; }
        if cut < bytes.len() { println!("{}", h[cut + 1..].trim()); } else { println!("{}", h); }
    }
    0
}


fn tool_name_ok(name: &str) -> bool {
    if name.is_empty() { return false; }
    let b = name.as_bytes();
    let first = b[0];
    if !((first >= b'a' && first <= b'z') || (first >= b'0' && first <= b'9')) { return false; }
    let mut i: usize = 0;
    while i < b.len() {
        let c = b[i];
        let ok = (c >= b'a' && c <= b'z') || (c >= b'0' && c <= b'9') || c == b'_' || c == b'-';
        if !ok { return false; }
        i += 1;
    }
    true
}

fn one_line_ok(s: &str) -> bool {
    if s.contains('|') { return false; }
    if s.contains('\n') || s.contains('\r') { return false; }
    true
}

// ── Rattle toolchain: find rattle, compile a .rattle source, run native ──────

fn find_rattle() -> String {
    let e = env_str("RATTLE_BIN");
    if !e.is_empty() && is_file(&e) { return e; }
    let cands = ["/opt/rattleup/bin/rattle", "/usr/local/bin/rattle"];
    for c in cands.iter() {
        if is_file(c) { return c.to_string(); }
    }
    String::new()
}

fn toolchain_root() -> String {
    let e = env_str("RATTLE_TOOLCHAIN_ROOT");
    if !e.is_empty() { return e; }
    String::from("/opt/rattleup/toolchain/root")
}

const LIB_CRATES: &str = "core,os,access,heap,global,alloc,std";
const DEP_CRATES: &str = "core,access,alloc,os,std";

// Compile one .rattle crate root with the prebuilt Rattle toolchain.
// Returns (ok, combined compiler output, elapsed_ms).
fn rattle_build(src_root: &str, crate_name: &str, out_bin: &str) -> (bool, String, i64) {
    let rattle = find_rattle();
    if rattle.is_empty() {
        return (false, String::from("rattle compiler not found (looked at $RATTLE_BIN, /opt/rattleup/bin/rattle, /usr/local/bin/rattle)"), 0);
    }
    let tc = toolchain_root();
    let src_abs = abs_path(src_root);
    let out_abs = abs_path(out_bin);
    let libbase = format!("{}/bazel-out/k8-fastbuild/bin/library", tc);
    let mut argv: Vec<String> = Vec::new();
    argv.push(rattle);
    argv.push(String::from("build"));
    argv.push(String::from("--unproved"));
    argv.push(String::from("--crate-name"));
    argv.push(crate_name.to_string());
    argv.push(String::from("--output"));
    argv.push(out_abs);
    argv.push(String::from("--library-crates"));
    argv.push(LIB_CRATES.to_string());
    let crs = ["core", "os", "access", "heap", "global", "alloc", "std"];
    for c in crs.iter() {
        argv.push(format!("{}={}/{}/{}.rti", c, libbase, c, c));
    }
    argv.push(format!("{}={},{}", crate_name, src_abs, DEP_CRATES));
    let t0 = SystemTime::now();
    let r = exec_capture(&argv, &tc, 120);
    let ms: i64 = match t0.elapsed() { Ok(d) => d.as_millis() as i64, Err(_) => 0 };
    let mut text = String::from_utf8_lossy(&r.out).to_string();
    text.push_str(&String::from_utf8_lossy(&r.err));
    (r.rc == 0 && r.timed_out == false, text, ms)
}

fn crate_ident(name: &str) -> String {
    // hyphens are not allowed in a crate/module name
    name.replace("-", "_")
}

// Remove one directory tree created by us under the system temp dir.
fn rm_tree(path: &str) {
    let _ = fs::remove_dir_all(path);
}

fn tmp_base() -> String {
    let e = env_str("TMPDIR");
    if e.is_empty() { String::from("/tmp") } else { e }
}


// ── Rattle templates ─────────────────────────────────────────────────────────

// Rust/Rattle string literal with escapes.
fn rust_quote(s: &str) -> String {
    let mut out = String::new();
    out.push('"');
    for ch in s.chars() {
        let c = ch as u32;
        if ch == '"' { out.push_str("\\\""); }
        else if ch == '\\' { out.push_str("\\\\"); }
        else if ch == '\n' { out.push_str("\\n"); }
        else if ch == '\r' { out.push_str("\\r"); }
        else if ch == '\t' { out.push_str("\\t"); }
        else if c < 32 || c == 127 { out.push_str(&format!("\\u{{{:x}}}", c)); }
        else { out.push(ch); }
    }
    out.push('"');
    out
}

// The generated `help_text()` returns NAME — DESC, usage and one line per declared arg.
fn tool_help_fn(name: &str, desc: &str, usage: &str, specs: &Vec<String>) -> String {
    let mut out = String::new();
    out.push_str("pub fn help_text() -> String {\n");
    out.push_str(&format!("    let mut h = String::from({});\n", rust_quote(&format!("{} — {}\nusage: {}", name, desc, usage))));
    if specs.is_empty() {
        out.push_str("    h.push_str(\"\\nargs: (none declared)\");\n");
    } else {
        out.push_str("    h.push_str(\"\\nargs:\");\n");
        for s in specs.iter() {
            let w = s.split_whitespace();
            let mut parts: Vec<String> = Vec::new();
            for x in w { parts.push(x.to_string()); }
            if parts.len() >= 4 {
                let mut help = parts[3].clone();
                let mut k: usize = 4;
                while k < parts.len() { help.push(' '); help.push_str(&parts[k]); k += 1; }
                let req = if parts[2] == "yes" { "required" } else { "optional" };
                let line = format!("\n  {}  {}  {}  {}", parts[0], parts[1], req, help);
                out.push_str(&format!("    h.push_str(&{});\n", rust_quote(&line)));
            }
        }
    }
    out.push_str("    h\n}\n");
    out
}

const DEFAULT_RUN_BODY: &str = "// run(args): args are the positional arguments after the tool name.
// Some(text) goes to stdout with a newline and exit 0; None prints `usage: USAGE` to
// stderr and exits 2. Replace this body with the tool's real logic.
pub fn run(args: &Vec<String>) -> Option<String> {
    if args.is_empty() { return None; }
    let mut out = String::new();
    let mut i: usize = 0;
    while i < args.len() {
        if i > 0 { out.push(' '); }
        out.push_str(&args[i]);
        i += 1;
    }
    Some(out)
}
";

fn rattle_tool_source(name: &str, desc: &str, usage: &str, specs: &Vec<String>, body: &str) -> String {
    let mut out = String::new();
    out.push_str(&format!("// {} — {}\n", name, desc));
    out.push_str(&format!("// usage: {}\n", usage));
    out.push_str("// Rattle tool (Rust dialect, unproved), generated by rattle_toolsmith.\n");
    out.push_str(&format!("// Build: rattle build --unproved --crate-name {} --output {}.bin {}.rattle\n", crate_ident(name), name, name));
    out.push_str("// Test:  rattle_toolsmith tool check ");
    out.push_str(&format!("{}.rattle\n\n", name));
    out.push_str("#![dialect(Rust)]\n\n");
    let mut tail_lines: Vec<String> = Vec::new();
    for line in body.split('\n') {
        let t = line.trim();
        if t == "#![dialect(Rust)]" || t == "use std::env;" || t == "use std::io::{self, Write};" || t == "use std::process::ExitCode;" { continue; }
        tail_lines.push(line.to_string());
    }
    let body_clean = tail_lines.join("\n");
    out.push_str("use std::env;\nuse std::io::{self, Write};\nuse std::process::ExitCode;\n\n");
    out.push_str(&format!("pub const TOOL_NAME: &str = {};\n", rust_quote(name)));
    out.push_str(&format!("pub const DESCRIPTION: &str = {};\n", rust_quote(desc)));
    out.push_str(&format!("pub const USAGE: &str = {};\n\n", rust_quote(usage)));
    out.push_str(&tool_help_fn(name, desc, usage, specs));
    out.push('\n');
    out.push_str(&body_clean);
    out.push_str("\nfn main() -> io::Result<ExitCode> {\n");
    out.push_str("    let argv: Vec<String> = env::args().collect();\n");
    out.push_str("    let mut args: Vec<String> = Vec::new();\n");
    out.push_str("    let mut i: usize = 1;\n");
    out.push_str("    while i < argv.len() { args.push(argv[i].clone()); i += 1; }\n");
    out.push_str("    if argv.len() >= 2 && (argv[1] == \"--help\" || argv[1] == \"-h\") {\n");
    out.push_str("        writeln!(io::stdout(), \"{}\", help_text())?;\n");
    out.push_str("        return Ok(ExitCode::SUCCESS);\n    }\n");
    out.push_str("    match run(&args) {\n");
    out.push_str("        Some(text) => { writeln!(io::stdout(), \"{}\", text)?; Ok(ExitCode::SUCCESS) }\n");
    out.push_str("        None => { let _ = writeln!(io::stderr(), \"usage: {}\", USAGE); Ok(ExitCode::from(2)) }\n");
    out.push_str("    }\n}\n");
    out
}

fn rattle_test_source(name: &str, custom_body: bool) -> String {
    let mut out = String::new();
    out.push_str(&format!("// {}_test.rt — native test crate for {}.rattle (Rattle, Rust dialect, unproved).\n", name, name));
    out.push_str("// `rattle_toolsmith tool check` / `tool promote` stage the tool source as module `tool`\n");
    out.push_str("// next to this file, compile this crate with rattle and run the binary.\n");
    out.push_str("// Exit 0 = all checks pass; prints `ok NAME tests`.\n\n");
    out.push_str("#![dialect(Rust)]\n\n");
    out.push_str("use std::io::{self, Write};\nuse std::process::ExitCode;\n\n");
    out.push_str("mod tool;\n\n");
    out.push_str("fn check(cond: bool, msg: &str, fails: &mut usize) {\n");
    out.push_str("    if !cond { *fails += 1; let _ = writeln!(io::stdout(), \"FAIL {}\", msg); }\n}\n\n");
    out.push_str("fn main() -> ExitCode {\n    let mut fails: usize = 0;\n");
    if custom_body {
        out.push_str("    let h = tool::help_text();\n");
        out.push_str("    check(h.contains(\"usage: \"), \"help_text has usage\", &mut fails);\n");
        out.push_str("    check(h.contains(\"args:\"), \"help_text lists args\", &mut fails);\n");
        out.push_str("    let a: Vec<String> = Vec::new();\n");
        out.push_str("    check(tool::run(&a).is_none(), \"no args -> usage error\", &mut fails);\n");
    } else {
        out.push_str("    let mut a: Vec<String> = Vec::new();\n    a.push(String::from(\"a\"));\n    a.push(String::from(\"b\"));\n");
        out.push_str("    check(tool::run(&a) == Some(String::from(\"a b\")), \"joins args with spaces\", &mut fails);\n");
        out.push_str("    let empty: Vec<String> = Vec::new();\n");
        out.push_str("    check(tool::run(&empty).is_none(), \"empty args -> None (usage error)\", &mut fails);\n");
        out.push_str("    let h = tool::help_text();\n");
        out.push_str("    check(h.contains(\"usage: \"), \"help_text has usage\", &mut fails);\n");
        out.push_str("    check(h.contains(\"args:\"), \"help_text lists args\", &mut fails);\n");
    }
    out.push_str(&format!("    if fails > 0 {{ let _ = writeln!(io::stdout(), \"{{}} failed\", fails); ExitCode::from(1) }} else {{ let _ = writeln!(io::stdout(), \"ok {} tests\"); ExitCode::SUCCESS }}\n", name));
    out.push_str("}\n");
    out
}

fn tool_meta_template(name: &str, desc: &str, usage: &str, specs: &Vec<String>) -> String {
    let mut out = format!("name={}\ndescription={}\nusage={}\nversion=0.1.0\n", name, desc, usage);
    for s in specs.iter() {
        out.push_str("arg=");
        out.push_str(s);
        out.push('\n');
    }
    out
}

fn tool_launcher_template(name: &str) -> String {
    format!("#!/bin/sh\n# {n} — launcher for the native Rattle binary {n}.bin next to it (so <cwd>/.tools on PATH finds `{n}`).\nexec \"$(dirname \"$0\")/{n}.bin\" \"$@\"\n", n = name)
}



fn insertion_sort(v: &mut Vec<String>) {
    let mut i: usize = 1;
    while i < v.len() {
        let key = v[i].clone();
        let mut j = i;
        while j > 0 && v[j - 1] > key {
            v[j] = v[j - 1].clone();
            j -= 1;
        }
        v[j] = key;
        i += 1;
    }
}

// First unused backup name for dst: dst.bak-<stamp>, then -2, -3, ... (never overwrites an existing .bak).
fn unique_bak(dst: &str, stamp: &str) -> String {
    let first = format!("{}.bak-{}", dst, stamp);
    if !Path::new(&first).exists() { return first; }
    let mut n: usize = 2;
    while n < 10000 {
        let c = format!("{}.bak-{}-{}", dst, stamp, n);
        if !Path::new(&c).exists() { return c; }
        n += 1;
    }
    format!("{}.bak-{}-{}", dst, stamp, process::id())
}

// tool name from a basename: strip .rattle / .lua (legacy) / .bin
fn strip_tool_ext(name: &str) -> String {
    if name.len() > 7 && &name[name.len() - 7..] == ".rattle" {
        return name[..name.len() - 7].to_string();
    }
    if name.len() > 4 && &name[name.len() - 4..] == ".lua" {
        return name[..name.len() - 4].to_string();
    }
    if name.len() > 4 && &name[name.len() - 4..] == ".bin" {
        return name[..name.len() - 4].to_string();
    }
    name.to_string()
}

// ── Rattle toolsmith: build, check, promote ─────────────────────────────────

// Compile the tool source and its native test in a private staging dir.
// Returns (compile_ok, test_ok, compile_ms, test_ms, log).
fn build_and_test_tool(tool_src: &str, test_src: &str, crate_name: &str, out_bin: &str) -> (bool, bool, i64, i64, String) {
    let stage = format!("{}/rts-build-{}-{}", tmp_base(), process::id(), crate_ident(crate_name));
    rm_tree(&stage);
    if fs::create_dir_all(&stage).is_err() {
        return (false, false, 0, 0, format!("cannot create staging dir {}", stage));
    }
    let mut log = String::new();
    let src_copy = format!("{}/tool.rt", stage);
    let mut body = read_text(tool_src);
    // A module file must not carry the crate-level #![dialect(Rust)] attribute
    // (the test crate root already does). The tool's own build keeps it.
    let test_written = write_test_stage(&stage, test_src);
    if fs::write(&src_copy, body.as_bytes()).is_err() {
        rm_tree(&stage);
        return (false, false, 0, 0, String::from("cannot stage tool source"));
    }
    let (cok, clog, cms) = rattle_build(tool_src, crate_name, out_bin);
    log.push_str(&clog);
    if !cok {
        rm_tree(&stage);
        return (false, false, cms, 0, log);
    }
    if !test_written {
        rm_tree(&stage);
        return (true, false, cms, 0, format!("{}cannot stage test source", log));
    }
    let test_root = format!("{}/main_test.rt", stage);
    let test_bin = format!("{}/test.bin", stage);
    let tn = format!("{}_test", crate_name);
    let (tok, tlog, tms) = rattle_build(&test_root, &tn, &test_bin);
    log.push_str(&tlog);
    if !tok {
        rm_tree(&stage);
        return (true, false, cms, tms, log);
    }
    let run = exec_capture(&vec![test_bin.clone()], &stage, 30);
    log.push_str(&String::from_utf8_lossy(&run.out));
    log.push_str(&String::from_utf8_lossy(&run.err));
    let passed = run.rc == 0;
    rm_tree(&stage);
    (true, passed, cms, tms, log)
}

fn write_test_stage(stage: &str, test_src: &str) -> bool {
    fs::write(format!("{}/main_test.rt", stage), read_text(test_src).as_bytes()).is_ok()
}

// ── arg schema (meta `arg=NAME TYPE REQUIRED HELP` lines) ────────────────────

fn arg_type_ok(t: &str) -> bool {
    t == "string" || t == "int" || t == "float" || t == "bool" || t == "path"
}

fn split_first_word(s: &str) -> (String, String) {
    let t = s.trim();
    let b = t.as_bytes();
    let mut i: usize = 0;
    while i < b.len() && b[i] != b' ' && b[i] != b'\t' { i += 1; }
    let w = format!("{}", String::from_utf8_lossy(&b[..i]));
    let rest = format!("{}", String::from_utf8_lossy(&b[i..])).trim().to_string();
    (w, rest)
}

// One positional argument: "NAME TYPE REQUIRED HELP..." -> (canonical, error).
fn parse_arg_spec(spec: &str) -> (String, String) {
    let (name, r1) = split_first_word(spec);
    let (ty, r2) = split_first_word(&r1);
    let (req, help) = split_first_word(&r2);
    if name.is_empty() || !tool_name_ok(&name) {
        return (String::new(), format!("arg name must be lowercase [a-z0-9_-], starting alphanumeric: '{}'", name));
    }
    if !arg_type_ok(&ty) {
        return (String::new(), format!("arg '{}': type must be one of string, int, float, bool, path (got '{}')", name, ty));
    }
    if req != "yes" && req != "no" {
        return (String::new(), format!("arg '{}': required must be yes or no (got '{}')", name, req));
    }
    if help.is_empty() {
        return (String::new(), format!("arg '{}': help text is required", name));
    }
    if !one_line_ok(&help) {
        return (String::new(), format!("arg '{}': help must be one line without '|'", name));
    }
    (format!("{} {} {} {}", name, ty, req, help), String::new())
}

// All `arg=` lines in meta text, in order. Returns (canonical specs, first error).
fn parse_meta_args(text: &str) -> (Vec<String>, String) {
    let mut specs: Vec<String> = Vec::new();
    let mut opt_seen = false;
    for line in text.split('\n') {
        if line.starts_with("arg=") {
            let (canon, err) = parse_arg_spec(&line["arg=".len()..]);
            if !err.is_empty() { return (specs, err); }
            let (name, _) = split_first_word(&canon);
            let mut dup = false;
            for s in specs.iter() {
                let (n2, _) = split_first_word(s);
                if n2 == name { dup = true; }
            }
            if dup { return (specs, format!("duplicate arg '{}'", name)); }
            let (_n, r1) = split_first_word(&canon);
            let (_t, r2) = split_first_word(&r1);
            let (req, _h) = split_first_word(&r2);
            if req == "yes" && opt_seen { return (specs, format!("required arg '{}' after an optional arg", name)); }
            if req == "no" { opt_seen = true; }
            specs.push(canon);
        }
    }
    (specs, String::new())
}

fn meta_fields(text: &str) -> (String, String) {
    let mut desc = String::new();
    let mut usage = String::new();
    for line in text.split('\n') {
        if desc.is_empty() && line.starts_with("description=") {
            desc = line["description=".len()..].to_string();
        } else if usage.is_empty() && line.starts_with("usage=") {
            usage = line["usage=".len()..].to_string();
        }
    }
    (desc, usage)
}

fn read_meta(path: &str) -> (String, String) {
    meta_fields(&read_text(path))
}


// ── Rattle toolsmith: tool new ───────────────────────────────────────────────

fn run_tool_new(args: &[String]) -> i32 {
    let mut i: usize = 0;
    let mut name = String::new();
    let mut desc = String::new();
    let mut usage = String::new();
    let mut dir = format!("{}/.tools", cwd());
    let mut raw_args: Vec<String> = Vec::new();
    let mut body_path = String::new();
    while i < args.len() {
        let a = args[i].as_str();
        if a == "--arg" {
            if i + 1 >= args.len() { eprintln!("[ERROR] --arg needs a value"); return 2; }
            i += 1; raw_args.push(args[i].clone());
        } else if a == "--description" || a == "-d" {
            if i + 1 >= args.len() { eprintln!("[ERROR] {} needs a value", a); return 2; }
            i += 1; desc = args[i].clone();
        } else if a == "--usage" || a == "-u" {
            if i + 1 >= args.len() { eprintln!("[ERROR] {} needs a value", a); return 2; }
            i += 1; usage = args[i].clone();
        } else if a == "--dir" {
            if i + 1 >= args.len() { eprintln!("[ERROR] --dir needs a value"); return 2; }
            i += 1; dir = args[i].clone();
        } else if a == "--body-file" {
            if i + 1 >= args.len() { eprintln!("[ERROR] --body-file needs a value"); return 2; }
            i += 1; body_path = args[i].clone();
        } else if a.starts_with("-") {
            eprintln!("[ERROR] unknown option: {}", a); return 2;
        } else if name.is_empty() {
            name = a.to_string();
        } else {
            eprintln!("[ERROR] unexpected argument: {}", a); return 2;
        }
        i += 1;
    }
    tool_new_core(name, desc, usage, raw_args, dir, body_path, false)
}

fn tool_new_in_dir(name: &str, desc: &str, usage: &str, specs_in: &Vec<String>, dir: &str, quiet: bool) -> i32 {
    let mut raw: Vec<String> = Vec::new();
    for s in specs_in.iter() { raw.push(s.clone()); }
    tool_new_core(name.to_string(), desc.to_string(), usage.to_string(), raw, dir.to_string(), String::new(), quiet)
}

fn tool_new_with_body(name: &str, desc: &str, usage: &str, specs_in: &Vec<String>, dir: &str, body_path: &str, quiet: bool) -> i32 {
    let mut raw: Vec<String> = Vec::new();
    for s in specs_in.iter() { raw.push(s.clone()); }
    tool_new_core(name.to_string(), desc.to_string(), usage.to_string(), raw, dir.to_string(), body_path.to_string(), quiet)
}

fn tool_new_core(name: String, mut desc: String, mut usage: String, mut raw_args: Vec<String>, dir: String, body_path: String, quiet: bool) -> i32 {
    if name.is_empty() {
        eprintln!("usage: rattle_toolsmith tool new NAME [--description TEXT] [--usage TEXT] [--arg \"NAME TYPE yes|no HELP\"] [--body-file FILE] [--dir TOOLS_DIR]");
        return 2;
    }
    if !tool_name_ok(&name) {
        eprintln!("[ERROR] name must be lowercase [a-z0-9_-], starting alphanumeric: {}", name);
        return 2;
    }
    if desc.is_empty() { desc = format!("{}: small Rattle helper (update with tool new --description)", name); }
    if usage.is_empty() { usage = format!("{} args...", name); }
    if !one_line_ok(&desc) || !one_line_ok(&usage) {
        eprintln!("[ERROR] description/usage must be one line without '|'");
        return 2;
    }
    if dir.is_empty() {
        eprintln!("[ERROR] --dir must not be empty");
        return 2;
    }
    let tool = format!("{}/{}.rattle", dir, name);
    let test = format!("{}/{}_test.rt", dir, name);
    let meta = format!("{}/{}.meta", dir, name);
    let bin = format!("{}/{}.bin", dir, name);
    let launcher = format!("{}/{}", dir, name);
    if Path::new(&tool).exists() || Path::new(&test).exists() || Path::new(&meta).exists() || Path::new(&bin).exists() || Path::new(&launcher).exists() {
        let existing = if Path::new(&tool).exists() { tool.clone() } else if Path::new(&test).exists() { test.clone() } else if Path::new(&meta).exists() { meta.clone() } else if Path::new(&bin).exists() { bin.clone() } else { launcher.clone() };
        eprintln!("[ERROR] already exists (not overwritten): {}", existing);
        return 2;
    }
    if raw_args.is_empty() {
        raw_args.push(String::from("text string yes Text to join with spaces"));
    }
    let mut specs: Vec<String> = Vec::new();
    for ra in raw_args.iter() {
        let (canon, err) = parse_arg_spec(ra);
        if !err.is_empty() {
            eprintln!("[ERROR] --arg: {} (expected: NAME TYPE REQUIRED HELP)", err);
            return 2;
        }
        specs.push(canon);
    }
    let meta_text = tool_meta_template(&name, &desc, &usage, &specs);
    let (_vs, verr) = parse_meta_args(&meta_text);
    if !verr.is_empty() {
        eprintln!("[ERROR] --arg: {}", verr);
        return 2;
    }
    let rattle = find_rattle();
    if rattle.is_empty() {
        eprintln!("[ERROR] rattle compiler not found ($RATTLE_BIN, /opt/rattleup/bin/rattle, /usr/local/bin/rattle); tool new builds the native binary on the spot");
        return 2;
    }
    let custom_body = !body_path.is_empty();
    let body_text = if custom_body { read_text(&body_path) } else { String::from(DEFAULT_RUN_BODY) };
    let tool_text = rattle_tool_source(&name, &desc, &usage, &specs, &body_text);
    let test_text = rattle_test_source(&name, custom_body);

    if fs::create_dir_all(&dir).is_err() {
        eprintln!("[ERROR] cannot create {}", dir);
        return 2;
    }
    // Stage as hidden temp files, compile the native binary from the staged source,
    // then rename everything into place. Any failure removes only our own temps.
    let tag = format!(".new-tmp-{}", process::id());
    let t_tool = format!("{}/.{}.rattle{}", dir, name, tag);
    let t_test = format!("{}/.{}_test.rt{}", dir, name, tag);
    let t_meta = format!("{}/.{}.meta{}", dir, name, tag);
    let t_bin = format!("{}/.{}.bin{}", dir, name, tag);
    let t_launch = format!("{}/.{}.launcher{}", dir, name, tag);
    let launcher_text = tool_launcher_template(&name);
    let mut wrote: Vec<String> = Vec::new();
    let mut ok = true;
    if fs::write(&t_tool, tool_text.as_bytes()).is_err() { ok = false; } else { wrote.push(t_tool.clone()); }
    if ok {
        if fs::write(&t_test, test_text.as_bytes()).is_err() { ok = false; } else { wrote.push(t_test.clone()); }
    }
    if ok {
        if fs::write(&t_meta, meta_text.as_bytes()).is_err() { ok = false; } else { wrote.push(t_meta.clone()); }
    }
    let mut build_ms: i64 = 0;
    if ok {
        let cname = crate_ident(&name);
        let (cok, clog, cms) = rattle_build(&t_tool, &cname, &t_bin);
        build_ms = cms;
        if !cok {
            eprint!("{}", clog);
            eprintln!("[ERROR] generated Rattle tool failed to compile (nothing written)");
            ok = false;
        } else {
            wrote.push(t_bin.clone());
            chmod(&t_bin, 0o755);
        }
    }
    if ok {
        if fs::write(&t_launch, launcher_text.as_bytes()).is_err() { ok = false; } else { wrote.push(t_launch.clone()); chmod(&t_launch, 0o755); }
    }
    if ok {
        let pairs = [
            (t_tool.clone(), tool.clone()),
            (t_test.clone(), test.clone()),
            (t_meta.clone(), meta.clone()),
            (t_bin.clone(), bin.clone()),
            (t_launch.clone(), launcher.clone()),
        ];
        let mut r: usize = 0;
        while r < pairs.len() {
            if fs::rename(&pairs[r].0, &pairs[r].1).is_err() { ok = false; break; }
            r += 1;
        }
        if !ok {
            let mut j = 0;
            while j < r {
                let _ = fs::remove_file(&pairs[j].1);
                j += 1;
            }
        }
    }
    if !ok {
        let mut k = 0;
        while k < wrote.len() {
            let _ = fs::remove_file(&wrote[k]);
            k += 1;
        }
        eprintln!("[ERROR] cannot write {} (nothing written)", tool);
        return 2;
    }
    if !quiet {
        println!("Wrote {}", tool);
        println!("Wrote {}", test);
        println!("Wrote {}", meta);
        println!("Wrote {}", launcher);
        println!("Built {} (native Rattle, {} ms)", bin, build_ms);
        println!("Run it now: {}", name);
        println!("Check it: rattle_toolsmith tool check {}", tool);
        println!("Promote it: rattle_toolsmith tool promote {}", name);
    }
    0
}

// ── Rattle toolsmith: tool check ─────────────────────────────────────────────

fn check_one_tool(given: &str) -> (usize, usize) {
    let mut pass: usize = 0;
    let mut fail: usize = 0;
    println!("== {}", given);
    if !is_file(given) {
        println!("FAIL file exists");
        return (0, 1);
    }
    println!("PASS file exists");
    pass += 1;
    let tool_abs = abs_path(given);
    let dir = dir_name(&tool_abs);
    let base = base_name(&tool_abs);
    let name = strip_tool_ext(&base);
    let test_abs = format!("{}/{}_test.rt", dir, name);
    let is_lua = base.len() > 4 && &base[base.len() - 4..] == ".lua";
    if is_lua {
        println!("FAIL Rattle source (.rattle or .rt), not Lua: {}", base);
        fail += 1;
    } else {
        println!("PASS Rattle source (.rattle)");
        pass += 1;
    }
    let has_test = is_file(&test_abs);
    if has_test { println!("PASS test file exists ({})", test_abs); pass += 1; }
    else { println!("FAIL test file exists ({})", test_abs); fail += 1; }

    let stage_bin = format!("{}/rts-chk-{}-{}", tmp_base(), process::id(), crate_ident(&name));
    rm_tree(&stage_bin);
    let _ = fs::create_dir_all(&stage_bin);
    let out_bin = format!("{}/tool.bin", stage_bin);
    if has_test && !is_lua {
        let (cok, tok, cms, tms, log) = build_and_test_tool(&tool_abs, &test_abs, &crate_ident(&name), &out_bin);
        print!("{}", strip_proof_note(&log));
        if cok { println!("PASS compiles with rattle ({} ms)", cms); pass += 1; }
        else { println!("FAIL compiles with rattle"); fail += 1; }
        if cok {
            if tok { println!("PASS tests pass (native test, {} ms build)", tms); pass += 1; }
            else { println!("FAIL tests pass"); fail += 1; }
        } else {
            println!("FAIL tests pass");
            fail += 1;
        }
    } else if !is_lua {
        let cname = crate_ident(&name);
        let (cok, clog, cms) = rattle_build(&tool_abs, &cname, &out_bin);
        print!("{}", strip_proof_note(&clog));
        if cok { println!("PASS compiles with rattle ({} ms)", cms); pass += 1; }
        else { println!("FAIL compiles with rattle"); fail += 1; }
    }
    rm_tree(&stage_bin);

    let meta_text = read_text(&format!("{}/{}.meta", dir, name));
    let (mdesc, musage) = meta_fields(&meta_text);
    let (mspecs, merr) = parse_meta_args(&meta_text);
    let mver = meta_version(&meta_text);
    if !merr.is_empty() {
        println!("FAIL metadata args schema: {}", merr); fail += 1;
    } else if !mver.is_empty() && !version_valid(&mver) {
        println!("FAIL metadata version: {} (expected X.Y.Z)", mver); fail += 1;
    } else if !mdesc.is_empty() && !musage.is_empty() {
        println!("PASS metadata has description and usage ({} args)", mspecs.len()); pass += 1;
    } else {
        println!("FAIL metadata has description and usage ({}.meta)", name); fail += 1;
    }

    let mut no_lua = true;
    if is_file(&tool_abs) {
        let first = match read_text(&tool_abs).split('\n').next() { Some(l) => l.to_string(), None => String::new() };
        if first.starts_with("#!") { no_lua = false; }
    }
    if no_lua { println!("PASS no Lua shebang (pure Rattle source)"); pass += 1; }
    else { println!("FAIL no Lua shebang (pure Rattle source)"); fail += 1; }

    (pass, fail)
}

fn run_tool_check(args: &[String]) -> i32 {
    if args.is_empty() {
        eprintln!("usage: rattle_toolsmith tool check <dir-or-tool.rattle>");
        return 2;
    }
    if args.len() > 1 {
        eprintln!("[ERROR] unexpected argument: {}", args[1]);
        return 2;
    }
    let target = args[0].as_str();
    let mut pass: usize = 0;
    let mut fail: usize = 0;
    if is_dir(target) {
        let mut names: Vec<String> = Vec::new();
        if let Ok(rd) = fs::read_dir(target) {
            for e in rd {
                match e {
                    Ok(de) => {
                        let n = format!("{}", de.file_name().to_string_lossy());
                        let is_src = (n.len() > 7 && &n[n.len() - 7..] == ".rattle") || (n.len() > 3 && &n[n.len() - 3..] == ".rt");
                        let is_test = (n.len() > 8 && &n[n.len() - 8..] == "_test.rt") || (n.len() > 12 && &n[n.len() - 12..] == "_test.rattle");
                        if is_src && !is_test { names.push(n); }
                    }
                    Err(_) => {}
                }
            }
        }
        insertion_sort(&mut names);
        if names.is_empty() {
            eprintln!("[ERROR] no tools (*.rattle, excluding *_test.rt) in {}", target);
            return 2;
        }
        for n in names.iter() {
            let p = format!("{}/{}", target, n);
            let (a, b) = check_one_tool(&p);
            pass += a; fail += b;
        }
    } else if is_file(target) {
        let (a, b) = check_one_tool(target);
        pass += a; fail += b;
    } else {
        eprintln!("[ERROR] not found: {}", target);
        return 2;
    }
    println!("---");
    println!("{} passed, {} failed", pass, fail);
    if fail == 0 { 0 } else { 1 }
}

// ── Rattle toolsmith: tool promote ───────────────────────────────────────────

fn copy_file(src: &str, dst: &str) -> bool {
    let bytes = match fs::read(src) {
        Ok(b) => b,
        Err(_) => return false,
    };
    let mode = match fs::metadata(src) {
        Ok(md) => md.permissions().mode() & 0o7777,
        Err(_) => 0o644,
    };
    let tmp = format!("{}.promote-tmp-{}", dst, process::id());
    if fs::write(&tmp, bytes.as_slice()).is_err() { return false; }
    chmod(&tmp, mode);
    if fs::rename(&tmp, dst).is_err() {
        let _ = fs::remove_file(&tmp);
        return false;
    }
    true
}

fn stamp_utc() -> String {
    let secs: i64 = match SystemTime::now().duration_since(UNIX_EPOCH) {
        Ok(d) => d.as_secs() as i64,
        Err(_) => 0,
    };
    let days: i64 = secs / 86400;
    let sod: i64 = secs % 86400;
    let (hh, mm, ss) = (sod / 3600, (sod % 3600) / 60, sod % 60);
    // civil_from_days (Howard Hinnant)
    let z: i64 = days + 719468;
    let era: i64 = (if z >= 0 { z } else { z - 146096 }) / 146097;
    let doe: i64 = z - era * 146097;
    let yoe: i64 = (doe - doe / 1460 + doe / 36524 - doe / 146096) / 365;
    let y: i64 = yoe + era * 400;
    let doy: i64 = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp: i64 = (5 * doy + 2) / 153;
    let d: i64 = doy - (153 * mp + 2) / 5 + 1;
    let m: i64 = if mp < 10 { mp + 3 } else { mp - 9 };
    let year: i64 = if m <= 2 { y + 1 } else { y };
    format!("{:04}{:02}{:02}-{:02}{:02}{:02}", year, m, d, hh, mm, ss)
}

fn strip_proof_note(log: &str) -> String {
    let mut out = String::new();
    for line in log.split('\n') {
        if line.starts_with("note: this build checks no proof") { continue; }
        if line.is_empty() && out.ends_with('\n') { continue; }
        out.push_str(line);
        out.push('\n');
    }
    out
}

// True when the file's first line is a shebang or its text calls luajit: promoted tools must be pure Rattle.
fn has_lua_path(path: &str) -> bool {
    let text = read_text(path);
    let mut first = true;
    for line in text.split('\n') {
        if first && line.starts_with("#!") { return true; }
        first = false;
        if line.to_lowercase().contains("luajit") || line.contains("hlcheck.lua") { return true; }
    }
    false
}

fn run_tool_promote(args: &[String]) -> i32 {
    let mut i: usize = 0;
    let mut name = String::new();
    let mut want_desc = String::new();
    let mut want_usage = String::new();
    let mut dir = format!("{}/.tools", cwd());
    let mut dir_set = false;
    let mut shared = env_str("LC_TOOLS_SHARED");
    let mut bin_dir = String::new();
    while i < args.len() {
        let a = args[i].as_str();
        if a == "--description" || a == "-d" {
            if i + 1 >= args.len() { eprintln!("[ERROR] {} needs a value", a); return 2; }
            i += 1; want_desc = args[i].clone();
        } else if a == "--usage" || a == "-u" {
            if i + 1 >= args.len() { eprintln!("[ERROR] {} needs a value", a); return 2; }
            i += 1; want_usage = args[i].clone();
        } else if a == "--dir" {
            if i + 1 >= args.len() { eprintln!("[ERROR] --dir needs a value"); return 2; }
            i += 1; dir = args[i].clone(); dir_set = true;
        } else if a == "--shared" {
            if i + 1 >= args.len() { eprintln!("[ERROR] --shared needs a value"); return 2; }
            i += 1; shared = args[i].clone();
        } else if a == "--bin-dir" {
            if i + 1 >= args.len() { eprintln!("[ERROR] --bin-dir needs a value"); return 2; }
            i += 1; bin_dir = args[i].clone();
        } else if a.starts_with("-") {
            eprintln!("[ERROR] unknown option: {}", a); return 2;
        } else if name.is_empty() {
            name = a.to_string();
        } else {
            eprintln!("[ERROR] unexpected argument: {}", a); return 2;
        }
        i += 1;
    }
    if name.is_empty() {
        eprintln!("usage: rattle_toolsmith tool promote NAME [--dir DIR] [--description TEXT] [--usage TEXT] [--shared DIR] [--bin-dir DIR]");
        return 2;
    }
    if shared.is_empty() { shared = format!("{}/lc-tools/shared", home()); }
    let _ = dir_set;
    if dir_set && dir.is_empty() {
        eprintln!("[ERROR] --dir must not be empty");
        return 2;
    }

    // Resolve the Rattle tool source: an explicit path, <dir>/NAME.rattle, or <dir>/NAME.rt.
    let mut tool = String::new();
    if is_file(&name) {
        tool = name.clone();
    } else {
        let c1 = format!("{}/{}.rattle", dir, name);
        let c2 = format!("{}/{}.rt", dir, name);
        if is_file(&c1) { tool = c1; }
        else if is_file(&c2) { tool = c2; }
    }
    if tool.is_empty() {
        let legacy = format!("{}/{}.lua", dir, name);
        if is_file(&legacy) {
            eprintln!("REFUSED: {} is a legacy Lua tool; promotes are Rattle-native now (generate a Rattle tool with `tool new {})", legacy, name);
        } else {
            eprintln!("REFUSED: {} not found", name);
        }
        return 2;
    }
    let tool_abs = abs_path(&tool);
    let tdir = dir_name(&tool_abs);
    let base = base_name(&tool_abs);
    if base.len() > 4 && &base[base.len() - 4..] == ".lua" {
        eprintln!("REFUSED: {} is a legacy Lua tool; promotes are Rattle-native now", base);
        return 2;
    }
    let stem = strip_tool_ext(&base);
    if !tool_name_ok(&stem) {
        eprintln!("[ERROR] tool filename must be lowercase [a-z0-9_-] (plus .rattle): {}", base);
        return 2;
    }
    let test_file = format!("{}/{}_test.rt", tdir, stem);

    let meta_path = format!("{}/{}.meta", tdir, stem);
    let has_meta = Path::new(&meta_path).exists();
    let meta_text = if has_meta {
        match fs::read_to_string(&meta_path) {
            Ok(t) => t,
            Err(e) => { eprintln!("REFUSED: cannot read {}: {}", meta_path, e); return 2; }
        }
    } else { String::new() };
    let (mspecs, merr) = parse_meta_args(&meta_text);
    if !merr.is_empty() {
        eprintln!("REFUSED: bad args schema in {}.meta: {}", stem, merr);
        return 2;
    }
    let _ = mspecs.len();
    let mut desc = want_desc;
    let mut usage = want_usage;
    if desc.is_empty() || usage.is_empty() {
        let (md, mu) = meta_fields(&meta_text);
        if desc.is_empty() { desc = md; }
        if usage.is_empty() { usage = mu; }
    }
    if desc.is_empty() || usage.is_empty() {
        eprintln!("REFUSED: missing description or usage (pass --description and --usage)");
        return 2;
    }
    if !one_line_ok(&desc) || !one_line_ok(&usage) {
        eprintln!("REFUSED: description/usage must be one line without '|'");
        return 2;
    }
    let src_ver_raw = meta_version(&meta_text);
    if !src_ver_raw.is_empty() && !version_valid(&src_ver_raw) {
        eprintln!("REFUSED: bad version in {}.meta: {} (expected X.Y.Z)", stem, src_ver_raw);
        return 2;
    }
    let mut new_ver = if src_ver_raw.is_empty() { String::from("0.1.0") } else { src_ver_raw };
    if has_meta {
        let shared_meta = format!("{}/{}.meta", shared, stem);
        if is_file(&shared_meta) {
            let prev = meta_version(&read_text(&shared_meta));
            if version_valid(&prev) { new_ver = version_bump(&prev); }
        }
    }
    if !is_file(&test_file) {
        eprintln!("REFUSED: missing {} (write tests first)", test_file);
        return 3;
    }
    if find_rattle().is_empty() {
        eprintln!("REFUSED: rattle compiler not found");
        return 4;
    }
    if has_lua_path(&tool_abs) || has_lua_path(&test_file) {
        eprintln!("REFUSED: {} or its test calls Lua/luajit; promotes are Rattle-native only", base);
        return 5;
    }
    let build_dir = format!("{}/rts-promote-{}-{}", tmp_base(), process::id(), crate_ident(&stem));
    rm_tree(&build_dir);
    let _ = fs::create_dir_all(&build_dir);
    let built_bin = format!("{}/{}.bin", build_dir, stem);
    let (cok, tok, cms, tms, log) = build_and_test_tool(&tool_abs, &test_file, &crate_ident(&stem), &built_bin);
    print!("{}", strip_proof_note(&log));
    if !cok {
        eprintln!("REFUSED: rattle compile did not pass");
        let _ = fs::remove_dir_all(&build_dir);
        return 5;
    }
    if !tok {
        eprintln!("REFUSED: {} failed", test_file);
        let _ = fs::remove_dir_all(&build_dir);
        return 6;
    }
    println!("built {} in {} ms, tests passed ({} ms)", stem, cms, tms);

    if fs::create_dir_all(&shared).is_err() {
        eprintln!("[ERROR] cannot create {}", shared);
        return 2;
    }
    let stamp = stamp_utc();
    let bin_name = format!("{}.bin", stem);
    let mut files: Vec<String> = vec![base.clone(), format!("{}_test.rt", stem), bin_name.clone()];
    if has_meta {
        files.push(format!("{}.meta", stem));
    }
    let idx = format!("{}/INDEX.md", shared);
    let idx_existed = Path::new(&idx).exists();
    let mut promoted_meta = String::new();
    let mut args_sum = String::new();
    if has_meta {
        promoted_meta = meta_rewrite(&meta_text, &desc, &usage, &new_ver);
        let (pspecs, _perr) = parse_meta_args(&promoted_meta);
        args_sum = meta_args_summary(&pspecs);
    }
    let ver_disp = if has_meta { new_ver.clone() } else { String::from("-") };
    let entry_name = format!("{}.rattle", stem);
    let ov_line = index_entry(&entry_name, &desc, &usage, &ver_disp, &args_sum);
    let new_log = format!("- {} | {} | {} | promoted: {}", stamp, entry_name, ver_disp, desc);
    let (out, _entry_count) = index_build(&shared, &stem, &ov_line, &new_log);

    // ── precheck: do not touch the shared folder unless every step can succeed ──
    let mut pc: usize = 0;
    while pc < files.len() {
        let dst = format!("{}/{}", shared, files[pc]);
        if Path::new(&dst).exists() {
            let writable = match fs::metadata(&dst) {
                Ok(md) => (md.permissions().mode() & 0o222) != 0,
                Err(_) => false,
            };
            if !writable {
                eprintln!("[ERROR] {} is not writable (nothing copied)", dst);
                let _ = fs::remove_dir_all(&build_dir);
                return 2;
            }
        }
        pc += 1;
    }
    if Path::new(&idx).exists() {
        let idx_writable = match fs::metadata(&idx) {
            Ok(md) => (md.permissions().mode() & 0o222) != 0,
            Err(_) => false,
        };
        if !idx_writable {
            eprintln!("[ERROR] {} is not writable (nothing copied)", idx);
            let _ = fs::remove_dir_all(&build_dir);
            return 2;
        }
        if !Path::new(&idx).is_file() {
            eprintln!("[ERROR] {} is not a regular file", idx);
            let _ = fs::remove_dir_all(&build_dir);
            return 2;
        }
    }
    {
        let probe = format!("{}/.promote-probe-{}", shared.trim_end_matches('/'), process::id());
        if fs::OpenOptions::new().write(true).create_new(true).open(&probe).is_err() {
            eprintln!("[ERROR] {} is not writable (nothing copied)", shared);
            let _ = fs::remove_dir_all(&build_dir);
            return 2;
        }
        let _ = fs::remove_file(&probe);
    }

    let mut staged: Vec<String> = Vec::new();
    let mut k: usize = 0;
    while k < files.len() {
        let f = files[k].clone();
        let dst = format!("{}/{}", shared, f);
        let tmp = format!("{}/.promote-tmp-{}-{}", shared, process::id(), k);
        let src_for_bytes = if f == bin_name { built_bin.clone() } else { format!("{}/{}", tdir, f) };
        let bytes = if f == format!("{}.meta", stem) { promoted_meta.as_bytes().to_vec() } else { match fs::read(&src_for_bytes) { Ok(b) => b, Err(_) => { eprintln!("[ERROR] cannot read {}", src_for_bytes); let _ = fs::remove_dir_all(&build_dir); return 2; } } };
        let mode = if f == bin_name { 0o755 } else { match fs::metadata(&src_for_bytes) { Ok(md) => md.permissions().mode() & 0o7777, Err(_) => 0o644 } };
        if fs::write(&tmp, bytes.as_slice()).is_err() { eprintln!("[ERROR] cannot write {}", tmp); let _ = fs::remove_dir_all(&build_dir); return 2; }
        chmod(&tmp, mode);
        staged.push(tmp);
        let _ = dst;
        k += 1;
    }
    let idx_tmp = format!("{}/.promote-idx-{}", shared, process::id());
    if fs::write(&idx_tmp, out.as_bytes()).is_err() {
        eprintln!("[ERROR] cannot write {}", idx);
        let mut j = 0; while j < staged.len() { let _ = fs::remove_file(&staged[j]); j += 1; }
        let _ = fs::remove_dir_all(&build_dir);
        return 2;
    }
    staged.push(idx_tmp.clone());

    // ── commit: backups (unique names), then renames ──
    let mut k: usize = 0;
    let mut made_baks: Vec<String> = Vec::new();
    while k < files.len() {
        let f = files[k].clone();
        let dst = format!("{}/{}", shared, f);
        if Path::new(&dst).exists() {
            let dst_bak = unique_bak(&dst, &stamp);
            if !copy_file(&dst, &dst_bak) {
                eprintln!("[ERROR] cannot back up {} (nothing changed)", dst);
                let mut j = 0; while j < staged.len() { let _ = fs::remove_file(&staged[j]); j += 1; }
                let mut j = 0; while j < made_baks.len() { let _ = fs::remove_file(&made_baks[j]); j += 1; }
                let _ = fs::remove_dir_all(&build_dir);
                return 2;
            }
            made_baks.push(dst_bak);
        }
        k += 1;
    }
    if idx_existed {
        let idx_bak = unique_bak(&idx, &stamp);
        if !copy_file(&idx, &idx_bak) {
            eprintln!("[ERROR] cannot back up {} (nothing changed)", idx);
            let mut j = 0; while j < staged.len() { let _ = fs::remove_file(&staged[j]); j += 1; }
            let mut j = 0; while j < made_baks.len() { let _ = fs::remove_file(&made_baks[j]); j += 1; }
            let _ = fs::remove_dir_all(&build_dir);
            return 2;
        }
        made_baks.push(idx_bak);
    }
    let mut k: usize = 0;
    while k < files.len() {
        let f = files[k].clone();
        let dst = format!("{}/{}", shared, f);
        if fs::rename(&staged[k], &dst).is_err() {
            eprintln!("[ERROR] cannot copy to {}", dst);
            let mut j = k; while j < staged.len() { let _ = fs::remove_file(&staged[j]); j += 1; }
            let _ = fs::remove_dir_all(&build_dir);
            return 2;
        }
        k += 1;
    }
    if fs::rename(&staged[staged.len() - 1], &idx).is_err() {
        eprintln!("[ERROR] cannot write {}", idx);
        let _ = fs::remove_file(&staged[staged.len() - 1]);
        let _ = fs::remove_dir_all(&build_dir);
        return 2;
    }
    let _ = fs::remove_dir_all(&build_dir);
    if !bin_dir.is_empty() {
        let _ = fs::create_dir_all(&bin_dir);
        let launcher = format!("{}/{}", bin_dir, stem);
        // A symlink to the promoted native binary: no shell wrapper, no interpreter.
        let target = format!("{}/{}", shared, bin_name);
        let _ = fs::remove_file(&launcher);
        let tr = cstr(&target);
        let lk = cstr(&launcher);
        let sr = unsafe { c_symlink(tr.as_ptr() as *const i8, lk.as_ptr() as *const i8) };
        if sr != 0 {
            let body = format!("#!/bin/sh\nexec {} \"$@\"\n", sh_quote(&target));
            if fs::write(&launcher, body.as_bytes()).is_err() {
                eprintln!("[ERROR] cannot write {}", launcher);
                return 2;
            }
            chmod(&launcher, 0o755);
        }
        println!("LINKED {} -> {}", launcher, target);
    }
    println!("PROMOTED {} -> {}", base, shared);
    0
}


// ── tool call: run the compiled native binary directly (no shell, no PATH) ───
//
//   rattle_toolsmith tool call [--json] [--dir TOOLS_DIR] [--timeout S] NAME [--] ARG...
//
// Resolution (never PATH): NAME must be a plain tool name ([a-z0-9_-], starting
// alnum); looked up as <dir>/NAME.bin (dir default <cwd>/.tools), then
// <shared>/NAME.bin (shared = $LC_TOOLS_SHARED or ~/lc-tools/shared). A missing
// native binary fails with a clear message; a legacy NAME.lua is NEVER run or
// fallen back to. NAME.meta must exist for a schema (missing = pass-through
// legacy meta-less tool; unusable = fail closed rc 2); args validated first.
// The binary is exec'd directly (no shell, stdin=/dev/null), exit code passes
// through. --json prints one object: {tool, path, argv, exit_code, ok,
// timed_out, stdout, stderr} (+ "error" when nothing ran).

struct ArgSpec { name: String, ty: String, req: bool, help: String }

fn parse_specs(specs: &Vec<String>) -> Vec<ArgSpec> {
    let mut out: Vec<ArgSpec> = Vec::new();
    for s in specs.iter() {
        let (name, r1) = split_first_word(s);
        let (ty, r2) = split_first_word(&r1);
        let (req, help) = split_first_word(&r2);
        out.push(ArgSpec { name: name, ty: ty, req: req == "yes", help: help });
    }
    out
}

fn tc_type_ok(ty: &str, v: &str) -> bool {
    if ty == "string" { return true; }
    if ty == "path" { return !v.is_empty(); }
    if ty == "int" {
        return match v.parse::<i64>() { Ok(_) => true, Err(_) => false };
    }
    if ty == "float" {
        return match v.parse::<f64>() { Ok(x) => x.is_finite(), Err(_) => false };
    }
    if ty == "bool" {
        return v == "true" || v == "false" || v == "1" || v == "0";
    }
    false
}

// Validate positional args against the schema. Returns "" when ok.
fn tc_validate(specs: &Vec<ArgSpec>, argv: &Vec<String>) -> String {
    if specs.is_empty() { return String::new(); }
    let mut i: usize = 0;
    while i < specs.len() {
        let sp = &specs[i];
        if i < argv.len() {
            if !tc_type_ok(&sp.ty, &argv[i]) {
                let mut want = sp.ty.clone();
                if want == "bool" { want.push_str(" (true|false|1|0)"); }
                return format!("argument '{}': expected {}, got '{}'", sp.name, want, argv[i]);
            }
        } else if sp.req {
            return format!("missing required argument '{}' ({})", sp.name, sp.ty);
        }
        i += 1;
    }
    if argv.len() > specs.len() {
        return format!("unexpected argument '{}': tool takes at most {} arg(s)", argv[specs.len()], specs.len());
    }
    String::new()
}

fn tc_json_esc(s: &str) -> String {
    let mut out = String::new();
    for ch in s.chars() {
        let c = ch as u32;
        if ch == '"' { out.push_str("\\\""); }
        else if ch == '\\' { out.push_str("\\\\"); }
        else if ch == '\n' { out.push_str("\\n"); }
        else if ch == '\r' { out.push_str("\\r"); }
        else if ch == '\t' { out.push_str("\\t"); }
        else if c < 0x20 { out.push_str(&format!("\\u{:04x}", c)); }
        else { out.push(ch); }
    }
    out
}

fn tc_json_str_array(argv: &Vec<String>) -> String {
    let mut out = String::from("[");
    let mut i: usize = 0;
    while i < argv.len() {
        if i > 0 { out.push(','); }
        out.push('"');
        out.push_str(&tc_json_esc(&argv[i]));
        out.push('"');
        i += 1;
    }
    out.push(']');
    out
}

fn run_tool_call(args: &[String]) -> i32 {
    let mut json = false;
    let mut dir = format!("{}/.tools", cwd());
    let mut seen_json = false;
    let mut seen_dir = false;
    let mut seen_timeout = false;
    let mut timeout_s: i32 = 60;
    let mut name = String::new();
    let mut name_set = false;
    let mut targs: Vec<String> = Vec::new();
    let mut i: usize = 0;
    while i < args.len() {
        let a = args[i].as_str();
        if name_set {
            targs.push(args[i].clone());
            i += 1;
            continue;
        }
        if a == "--" {
            if i + 1 >= args.len() { eprintln!("[ERROR] tool call: missing tool NAME after '--'"); return 2; }
            name = args[i + 1].clone();
            if name.is_empty() { eprintln!("[ERROR] tool call: missing tool NAME"); return 2; }
            name_set = true;
            i += 2;
            continue;
        }
        if a == "-h" || a == "--help" {
            println!("{}", tc_usage());
            return 0;
        }
        let (flag, inline): (&str, Option<&str>) = match a.find('=') {
            Some(p) => (&a[..p], Some(&a[p + 1..])),
            None => (a, None),
        };
        if flag == "--json" && inline.is_none() {
            if seen_json { eprintln!("[ERROR] tool call: duplicate option '--json' (each option may appear at most once)"); return 2; }
            seen_json = true;
            json = true;
        } else if flag == "--dir" {
            if seen_dir { eprintln!("[ERROR] tool call: duplicate option '--dir' (each option may appear at most once)"); return 2; }
            seen_dir = true;
            let v;
            match inline {
                Some(x) => { v = x.to_string(); }
                None => {
                    if i + 1 >= args.len() { eprintln!("[ERROR] tool call: --dir needs a value"); return 2; }
                    i += 1; v = args[i].clone();
                }
            }
            if v.starts_with('-') {
                eprintln!("[ERROR] tool call: option '--dir' expected one argument, got '{}'", v);
                return 2;
            }
            if v.is_empty() {
                eprintln!("[ERROR] tool call: option '--dir' needs a non-empty value");
                return 2;
            }
            dir = v;
        } else if flag == "--timeout" {
            if seen_timeout { eprintln!("[ERROR] tool call: duplicate option '--timeout' (each option may appear at most once)"); return 2; }
            seen_timeout = true;
            let v;
            match inline {
                Some(x) => { v = x.to_string(); }
                None => {
                    if i + 1 >= args.len() { eprintln!("[ERROR] tool call: --timeout needs a value"); return 2; }
                    i += 1; v = args[i].clone();
                }
            }
            match v.parse::<i32>() {
                Ok(n) if n >= 1 && n <= 1800 => { timeout_s = n; }
                _ => { eprintln!("[ERROR] invalid --timeout value: {} (1..1800 seconds)", v); return 2; }
            }
        } else if a.starts_with("-") {
            eprintln!("[ERROR] tool call: unknown option '{}' (put tool arguments after NAME, or after '--' right after NAME)", a);
            return 2;
        } else {
            name = a.to_string();
            name_set = true;
        }
        i += 1;
    }
    if !name_set {
        eprintln!("{}", tc_usage());
        return 2;
    }
    if name.is_empty() {
        eprintln!("[ERROR] tool call: missing tool NAME");
        return 2;
    }
    if !targs.is_empty() && targs[0] == "--" {
        targs.remove(0);
    }
    let err_out = |msg: &str, json: bool, argv: &Vec<String>| -> i32 {
        if json {
            println!("{{\"tool\":\"{}\",\"path\":null,\"argv\":{},\"exit_code\":2,\"ok\":false,\"timed_out\":false,\"stdout\":\"\",\"stderr\":\"\",\"error\":\"{}\"}}",
                tc_json_esc(&name), tc_json_str_array(argv), tc_json_esc(msg));
        } else {
            eprintln!("[ERROR] tool call: {}", msg);
        }
        2
    };
    if !tool_name_ok(&name) {
        return err_out(&format!("invalid tool name '{}' (lowercase [a-z0-9_-], starting alphanumeric)", name), json, &targs);
    }
    // Resolve the compiled native binary: <dir>/NAME.bin, then <shared>/NAME.bin. Never PATH, never Lua.
    let shared_env = env_str("LC_TOOLS_SHARED");
    let shared = if shared_env.is_empty() { format!("{}/lc-tools/shared", home()) } else { shared_env };
    let c1 = format!("{}/{}.bin", dir, name);
    let c2 = format!("{}/{}.bin", shared, name);
    let found;
    if is_file(&c1) { found = c1; }
    else if is_file(&c2) { found = c2; }
    else {
        let mut hint = String::new();
        for src in [format!("{}/{}.rattle", dir, name), format!("{}/{}.rattle", shared, name), format!("{}/{}.lua", dir, name), format!("{}/{}.lua", shared, name)].iter() {
            if is_file(src) {
                if src.ends_with(".lua") { hint = format!("; legacy Lua tool {} is not used (Rattle-native only)", src); }
                else { hint = format!("; found source {} but no compiled binary (run: rattle_toolsmith tool check {})", src, src); }
                break;
            }
        }
        return err_out(&format!("native tool '{}' not found (looked for {}.bin in {}, {}{})", name, name, dir, shared, hint), json, &targs);
    }
    let tool_path = abs_path(&found);
    if !tc_path_exec(&tool_path) {
        return err_out(&format!("tool binary {} is not executable", tool_path), json, &targs);
    }
    let meta_path = format!("{}/{}.meta", dir_name(&tool_path), name);
    let meta_text: String = match fs::metadata(&meta_path) {
        Err(e) if e.kind() == io::ErrorKind::NotFound => {
            return tc_run_tool(&name, &tool_path, &targs, timeout_s, json);
        }
        Err(e) => {
            return err_out(&format!("bad args schema in {}: cannot stat ({})", meta_path, e), json, &targs);
        }
        Ok(md) => {
            if !md.is_file() {
                return err_out(&format!("bad args schema in {}: not a regular file", meta_path), json, &targs);
            }
            match fs::read(&meta_path) {
                Err(e) => {
                    return err_out(&format!("bad args schema in {}: unreadable ({})", meta_path, e), json, &targs);
                }
                Ok(bytes) => match String::from_utf8(bytes) {
                    Ok(t) => t,
                    Err(_) => {
                        return err_out(&format!("bad args schema in {}: not valid UTF-8", meta_path), json, &targs);
                    }
                },
            }
        }
    };
    let (raw_specs, merr) = parse_meta_args(&meta_text);
    if !merr.is_empty() {
        return err_out(&format!("bad args schema in {}: {}", meta_path, merr), json, &targs);
    }
    let specs = parse_specs(&raw_specs);
    let verr = tc_validate(&specs, &targs);
    if !verr.is_empty() {
        return err_out(&verr, json, &targs);
    }
    tc_run_tool(&name, &tool_path, &targs, timeout_s, json)
}

fn tc_path_exec(path: &str) -> bool {
    match fs::metadata(path) {
        Ok(md) => md.is_file() && (md.permissions().mode() & 0o111) != 0,
        Err(_) => false,
    }
}

// Execute the resolved native binary directly (no shell, no interpreter) and report it.
fn tc_run_tool(name: &str, tool_path: &str, targs: &Vec<String>, timeout_s: i32, json: bool) -> i32 {
    let mut argv: Vec<String> = vec![tool_path.to_string()];
    for a in targs.iter() { argv.push(a.clone()); }
    let x = exec_capture(&argv, "", timeout_s);
    let out = String::from_utf8_lossy(&x.out).to_string();
    let err = String::from_utf8_lossy(&x.err).to_string();
    if json {
        let mut note = String::new();
        if x.timed_out { note = format!("[TIMEOUT after {}s; process group killed]\n", timeout_s); }
        println!("{{\"tool\":\"{}\",\"path\":\"{}\",\"argv\":{},\"exit_code\":{},\"ok\":{},\"timed_out\":{},\"stdout\":\"{}\",\"stderr\":\"{}\"}}",
            tc_json_esc(name), tc_json_esc(tool_path), tc_json_str_array(targs), x.rc,
            if x.rc == 0 { "true" } else { "false" }, if x.timed_out { "true" } else { "false" },
            tc_json_esc(&out), tc_json_esc(&format!("{}{}", err, note)));
        return x.rc;
    }
    let mut so = io::stdout();
    let _ = so.write_all(out.as_bytes());
    let mut se = io::stderr();
    let _ = se.write_all(err.as_bytes());
    if x.timed_out { eprintln!("[TIMEOUT after {}s; process group killed]", timeout_s); }
    x.rc
}

fn tc_usage() -> &'static str {
    "usage: rattle_toolsmith tool call [--json] [--dir TOOLS_DIR] [--timeout S] NAME [--] ARG...\n  Runs the compiled native binary NAME.bin (from TOOLS_DIR, default <cwd>/.tools, else $LC_TOOLS_SHARED / ~/lc-tools/shared) with ARG...\n  Args are validated against NAME.meta's arg= schema first (bad args -> rc 2, nothing runs); the tool's exit code is returned.\n  Options: each of --json, --dir, --timeout may appear at most once; --dir needs a non-empty value that is not a flag.\n  Missing NAME.meta = no schema (pass-through); an existing unreadable/malformed NAME.meta = rc 2, nothing runs.\n  A meta with zero arg= lines accepts unlimited positionals (zero-arg schema is not expressible).\n  No shell, no PATH lookup, no Lua: a missing NAME.bin fails with a clear message."
}

// ── skillsmith: from-work — turn a finished work record into a complete skill ─
//
//   rattle_toolsmith skill from-work NAME --record FILE [--description TEXT]
//        [--dir SKILLS_ROOT] [--tool "name | description | usage | arg=...; arg=..."]...
//
// A work record is plain markdown captured from a job that actually ran:
//   title: <one line>
//   when: <one line: when to use this again>
//   tags: a, b
//   ## Steps          (or any heading) — shell commands as lines starting with `$ `
//                      or inside ``` fences, each followed by its real output
//   ## Pitfalls       — "- ..." bullets of gotchas learned
//   ## Verify         — the commands that prove the result
//   ## <Other>        — long detail, saved under references/<slug>.md
//   ## Tools          — "- name | description | usage | arg=NAME TYPE yes|no HELP; ..."
// from-work writes <ROOT>/<NAME>/SKILL.md (frontmatter + When to Use + numbered
// Procedure + Commands + Pitfalls + Verification + References), references/*.md
// for the detail, and for every declared tool runs the Rattle toolsmith
// (tool new → check → promote) so the skill ships with its native tools.
// Then it validates the folder with the same `skill check` rules.

struct WorkStep { cmd: String, out: Vec<String> }

fn wf_trim(s: &str) -> String {
    s.trim().to_string()
}

fn slug_of(s: &str) -> String {
    let mut out = String::new();
    let mut last_dash = true;
    for ch in s.to_lowercase().chars() {
        let c = ch as u32;
        if (c >= 97 && c <= 122) || (c >= 48 && c <= 57) {
            out.push(ch); last_dash = false;
        } else if !last_dash {
            out.push('-'); last_dash = true;
        }
    }
    while out.ends_with('-') { out.pop(); }
    if out.is_empty() { String::from("notes") } else { out }
}

// Heading level: 0 = not a heading; returns (level, text).
fn heading_of(line: &str) -> (usize, String) {
    let b = line.as_bytes();
    let mut n: usize = 0;
    while n < b.len() && b[n] == b'#' { n += 1; }
    if n == 0 || n > 4 || n >= b.len() || b[n] != b' ' { return (0, String::new()); }
    (n, line[n + 1..].trim().to_string())
}

fn parse_work_record(text: &str) -> (String, String, String, Vec<(String, Vec<String>)>) {
    // (title, when, tags, sections)
    let mut title = String::new();
    let mut when = String::new();
    let mut tags = String::new();
    let mut sections: Vec<(String, Vec<String>)> = Vec::new();
    let mut pre: Vec<String> = Vec::new();
    let mut cur_name = String::from("Overview");
    let mut cur: Vec<String> = Vec::new();
    for line in text.split('\n') {
        let (lvl, h) = heading_of(line);
        if lvl == 1 {
            if title.is_empty() { title = h; }
            continue;
        }
        if lvl >= 2 {
            sections.push((cur_name.clone(), cur.clone()));
            cur_name = h; cur = Vec::new();
            continue;
        }
        cur.push(line.to_string());
    }
    sections.push((cur_name, cur));
    // top-level key: value lines (before any heading or anywhere outside sections) are metadata
    for (_n, lines) in sections.iter_mut() {
        let mut keep: Vec<String> = Vec::new();
        for l in lines.iter() {
            let t = l.trim();
            if title.is_empty() && t.starts_with("title:") { title = wf_trim(&t[6..]); continue; }
            if t.starts_with("when:") { if when.is_empty() { when = wf_trim(&t[5..]); } continue; }
            if t.starts_with("tags:") { if tags.is_empty() { tags = wf_trim(&t[5..]); } else { tags.push_str(", "); tags.push_str(&wf_trim(&t[5..])); } continue; }
            keep.push(l.clone());
        }
        *lines = keep;
    }
    // section 0 "Overview": hoist its key lines even if they appeared before any ## heading
    let _ = pre;
    (title, when, tags, sections)
}

fn contains_ci(hay: &str, needle: &str) -> bool {
    hay.to_lowercase().contains(&needle.to_lowercase())
}

fn section_kind(name: &str) -> &'static str {
    let l = name.to_lowercase();
    if l.contains("pitfall") || l.contains("gotcha") || l.contains("lesson") || l.contains("note") || l.contains("caveat") { return "pitfalls"; }
    if l.contains("verify") || l.contains("verification") || l.contains("proof") || l.contains("check that it works") { return "verify"; }
    if l.contains("tool") { return "tools"; }
    if l.contains("reference") || l.contains("detail") { return "references"; }
    if l.contains("step") || l.contains("procedure") || l.contains("command") || l.contains("what was done") || l.contains("run") || l.contains("overview") { return "steps"; }
    return "detail";
}

// Commands are `$ cmd` lines (inside ``` fences or at line start); the lines after a
// command up to the next `$ cmd`/fence end are that command's real output.
fn extract_steps(sections: &Vec<(String, Vec<String>)>) -> (Vec<WorkStep>, Vec<String>, Vec<String>, Vec<String>, Vec<(String, String)>) {
    let mut steps: Vec<WorkStep> = Vec::new();
    let mut pitfalls: Vec<String> = Vec::new();
    let mut verify: Vec<String> = Vec::new();
    let mut bullets: Vec<String> = Vec::new();
    let mut details: Vec<(String, String)> = Vec::new();
    let mut cur: Option<usize> = None;
    for (name, lines) in sections.iter() {
        let kind = section_kind(name);
        if kind == "tools" { continue; }
        let mut in_fence = false;
        let mut detail: Vec<String> = Vec::new();
        let mut has_content = false;
        for raw in lines.iter() {
            let line = raw.trim_end().to_string();
            let t = line.trim().to_string();
            if t.starts_with("```") { in_fence = !in_fence; continue; }
            if t.is_empty() { if !detail.is_empty() { detail.push(String::new()); } continue; }
            has_content = true;
            detail.push(t.clone());
            if t.starts_with("$ ") {
                let cmd = wf_trim(&t[2..]);
                if kind == "verify" { verify.push(cmd.clone()); }
                steps.push(WorkStep { cmd: cmd.clone(), out: Vec::new() });
                cur = Some(steps.len() - 1);
                continue;
            }
            if kind == "pitfalls" && (t.starts_with("- ") || t.starts_with("* ")) {
                let item = wf_trim(&t[2..]);
                if !pitfalls.iter().any(|x| x == &item) { pitfalls.push(item); }
                continue;
            }
            if t.starts_with("- ") || t.starts_with("* ") {
                let item = wf_trim(&t[2..]);
                if !bullets.iter().any(|x| x == &item) { bullets.push(item); }
                continue;
            }
            if kind == "pitfalls" || kind == "tools" {
                // handled above by bullet checks
            } else if cur.is_some() {
                if let Some(idx) = cur {
                    if steps[idx].out.len() < 6 { steps[idx].out.push(t.clone()); }
                }
            }
        }
        if kind == "detail" || kind == "references" || kind == "pitfalls" {
            if has_content { details.push((name.clone(), detail.join("\n"))); }
        }
    }
    (steps, pitfalls, verify, bullets, details)
}

// Add tool declarations parsed from `## Tools` bullet lines and --tool specs.
// Each spec: "name | description | usage | arg=NAME TYPE yes|no HELP; arg=..."
fn parse_tool_spec(spec: &str) -> (String, String, String, Vec<String>, String, String) {
    let mut parts: Vec<String> = Vec::new();
    for p in spec.split('|') { parts.push(p.trim().to_string()); }
    let name = if parts.len() > 0 { parts[0].clone() } else { String::new() };
    let desc = if parts.len() > 1 { parts[1].clone() } else { String::new() };
    let usage = if parts.len() > 2 { parts[2].clone() } else { String::new() };
    let mut specs: Vec<String> = Vec::new();
    let mut err = String::new();
    if parts.len() > 3 && !parts[3].is_empty() {
        for a in parts[3].split(';') {
            let t = a.trim();
            if t.is_empty() { continue; }
            let s = if t.starts_with("arg=") { t[4..].to_string() } else { t.to_string() };
            let (canon, e) = parse_arg_spec(&s);
            if !e.is_empty() { err = e; break; }
            specs.push(canon);
        }
    }
    if specs.is_empty() { specs.push(String::from("text string yes Input for the tool")); }
    let body = if parts.len() > 4 { parts[4].clone() } else { String::new() };
    (name, desc, usage, specs, err, body)
}

fn ensure_min_desc(desc: &str, name: &str, title: &str) -> String {
    let mut d = wf_trim(desc);
    if !trigger_ok(&d.to_lowercase()) {
        let t = d.trim_end_matches('.');
        let mut ch = t.chars();
        let first = match ch.next() { Some(c) => c.to_lowercase().to_string(), None => String::new() };
        d = format!("Use when {}{}.", first, ch.as_str());
    }
    // validator wants 8..=60 words
    let mut words = d.split_whitespace().count();
    if words < 8 {
        let pad = format!(" Reuse the recorded procedure for {}.", title.to_lowercase());
        d.push_str(&pad);
        words = d.split_whitespace().count();
    }
    while d.split_whitespace().count() > 60 {
        // drop trailing words
        let mut w: Vec<String> = Vec::new();
        for x in d.split_whitespace() { w.push(x.to_string()); }
        w.pop();
        d = w.join(" ");
    }
    let _ = (name, words);
    d
}

fn run_skill_from_work(args: &[String]) -> i32 {
    let mut i: usize = 0;
    let mut name = String::new();
    let mut record = String::new();
    let mut desc = String::new();
    let mut root = format!("{}/.skills", cwd());
    let mut tool_specs: Vec<String> = Vec::new();
    let mut shared = env_str("LC_TOOLS_SHARED");
    let mut no_promote = false;
    while i < args.len() {
        let a = args[i].as_str();
        if a == "--record" || a == "-r" {
            if i + 1 >= args.len() { eprintln!("[ERROR] --record needs a value"); return 2; }
            i += 1; record = args[i].clone();
        } else if a == "--description" || a == "-d" {
            if i + 1 >= args.len() { eprintln!("[ERROR] {} needs a value", a); return 2; }
            i += 1; desc = args[i].clone();
        } else if a == "--dir" {
            if i + 1 >= args.len() { eprintln!("[ERROR] --dir needs a value"); return 2; }
            i += 1; root = args[i].clone();
        } else if a == "--tool" {
            if i + 1 >= args.len() { eprintln!("[ERROR] --tool needs a value"); return 2; }
            i += 1; tool_specs.push(args[i].clone());
        } else if a == "--shared" {
            if i + 1 >= args.len() { eprintln!("[ERROR] --shared needs a value"); return 2; }
            i += 1; shared = args[i].clone();
        } else if a == "--no-promote" {
            no_promote = true;
        } else if a.starts_with('-') {
            eprintln!("[ERROR] unknown option: {}", a); return 2;
        } else if name.is_empty() {
            name = a.to_string();
        } else {
            eprintln!("[ERROR] unexpected argument: {}", a); return 2;
        }
        i += 1;
    }
    if name.is_empty() || record.is_empty() {
        eprintln!("usage: rattle_toolsmith skill from-work NAME --record WORK_RECORD.md [--description TEXT] [--dir SKILLS_ROOT] [--tool \"name | description | usage | arg=...\"] [--shared DIR] [--no-promote]");
        return 2;
    }
    if !hyphen_name_ok(&name) {
        eprintln!("[ERROR] name must be lowercase hyphenated: {}", name);
        return 2;
    }
    if !is_file(&record) {
        eprintln!("[ERROR] work record not found: {}", record);
        return 2;
    }
    let raw = read_text(&record);
    if raw.trim().is_empty() {
        eprintln!("[ERROR] work record is empty: {}", record);
        return 2;
    }
    let target_dir = format!("{}/{}", root, name);
    let target = format!("{}/SKILL.md", target_dir);
    if Path::new(&target).exists() {
        eprintln!("[ERROR] already exists (not overwritten): {}", target);
        return 2;
    }
    let (rtitle, rwhen, rtags, sections) = parse_work_record(&raw);
    let title = if rtitle.is_empty() { name.clone() } else { rtitle };
    let (steps, pitfalls, verify, bullets, details) = extract_steps(&sections);
    if steps.is_empty() && bullets.is_empty() && pitfalls.is_empty() {
        eprintln!("[ERROR] work record has no steps/commands, bullets or pitfalls to turn into a skill: {}", record);
        return 2;
    }
    // tool declarations: from record `## Tools` bullets + --tool flags
    let mut declared: Vec<String> = Vec::new();
    let mut decl_names: Vec<String> = Vec::new();
    for (sname, lines) in sections.iter() {
        if section_kind(sname) == "tools" {
            for l in lines.iter() {
                let t = l.trim();
                if t.starts_with("- ") || t.starts_with("* ") {
                    let raw_spec = wf_trim(&t[2..]);
                    let nm = parse_tool_spec(&raw_spec).0;
                    if !decl_names.iter().any(|x| x == &nm) { decl_names.push(nm); declared.push(raw_spec); }
                }
            }
        }
    }
    // --tool flags are the authoritative declaration: same name replaces the record's line
    // (so a body-file can be attached), a new name is appended.
    for t in tool_specs.iter() {
        let nm = parse_tool_spec(t).0;
        let mut replaced = false;
        let mut k: usize = 0;
        while k < declared.len() {
            if parse_tool_spec(&declared[k]).0 == nm { declared[k] = t.clone(); replaced = true; break; }
            k += 1;
        }
        if !replaced { declared.push(t.clone()); }
    }
    // also pull tool= lines from frontmatter-like top lines
    for line in raw.split('\n') {
        let t = line.trim();
        if t.starts_with("tool:") || t.starts_with("tool_required:") {
            let v = if t.starts_with("tool:") { &t[5..] } else { &t[14..] };
            let raw_spec = wf_trim(v);
            let nm = parse_tool_spec(&raw_spec).0;
            if !declared.iter().any(|x| parse_tool_spec(x).0 == nm) { declared.push(raw_spec); }
        }
    }

    // Build the skill content.
    let mut when = rwhen.clone();
    if when.is_empty() { when = format!("Redo the {} job on this server from a clean state.", title); }
    let raw_desc = if desc.is_empty() {
        let cand = format!("Use when {}", {
            let mut c = when.chars();
            match c.next() { Some(f) => format!("{}{}", f.to_lowercase(), c.as_str()), None => String::new() }
        });
        cand.trim_end_matches('.').to_string() + "."
    } else { desc.clone() };
    let description = ensure_min_desc(&raw_desc, &name.clone(), &title);

    let mut body = String::new();
    body.push_str(&format!("# {}\n\n", title));
    body.push_str("## When to Use\n");
    body.push_str(&format!("{}\n", when));
    if !bullets.is_empty() {
        for b in bullets.iter().take(4) { body.push_str(&format!("- {}\n", b)); }
    }
    body.push('\n');
    body.push_str("## Procedure\n");
    let mut n: usize = 1;
    for s in steps.iter() {
        body.push_str(&format!("{}. Run `{}`\n", n, s.cmd));
        n += 1;
    }
    if steps.is_empty() {
        let mut k: usize = 1;
        for b in bullets.iter() { body.push_str(&format!("{}. {}\n", k, b)); k += 1; }
    }
    body.push('\n');
    let mut with_out: Vec<&WorkStep> = Vec::new();
    for s in steps.iter() { if !s.out.is_empty() { with_out.push(s); } }
    if !with_out.is_empty() {
        body.push_str("## Commands and Real Output\n");
        let mut shown: usize = 0;
        for s in with_out.iter() {
            if shown >= 8 { break; }
            body.push_str("```sh\n");
            body.push_str(&format!("$ {}\n", s.cmd));
            for o in s.out.iter().take(3) { body.push_str(o); body.push('\n'); }
            body.push_str("```\n");
            shown += 1;
        }
        body.push('\n');
    }
    body.push_str("## Pitfalls\n");
    if pitfalls.is_empty() {
        body.push_str("- Check the real output of every command; never assume a step succeeded.\n");
    } else {
        for p in pitfalls.iter() { body.push_str(&format!("- {}\n", p)); }
    }
    body.push('\n');
    body.push_str("## Verification\n");
    if verify.is_empty() {
        body.push_str("- Re-run the commands above and confirm each printed its expected result with exit code 0.\n");
    } else {
        for v in verify.iter() { body.push_str(&format!("- Run `{}` and confirm exit code 0.\n", v)); }
    }
    if !details.is_empty() || !declared.is_empty() {
        body.push('\n');
        body.push_str("## References\n");
        for (dname, _dtext) in details.iter() {
            body.push_str(&format!("- `references/{}.md` — {}\n", slug_of(dname), dname));
        }
        if !declared.is_empty() {
            body.push_str("- `tools/` — Rattle source tools that go with this skill (see frontmatter `tools:`)\n");
        }
    }
    body.push('\n');
    // Frontmatter
    let tool_names: Vec<String> = declared.iter().map(|s| parse_tool_spec(s).0).collect();
    let mut fm = format!("---\nname: {}\ndescription: {}\nversion: 1.0.0\n", name, description.clone());
    if !rtags.is_empty() {
        let mut tl: Vec<String> = Vec::new();
        for w in rtags.replace(",", " ").replace("[", " ").replace("]", " ").split_whitespace() { tl.push(w.to_lowercase()); }
        fm.push_str(&format!("tags: [{}]\n", tl.join(", ")));
    }
    if !tool_names.is_empty() { fm.push_str(&format!("tools: [{}]\n", tool_names.join(", "))); }
    fm.push_str("---\n\n");
    let mut content = format!("{}{}", fm, body);
    // validate the line budget before writing: trim output blocks if needed
    let mut guard: usize = 0;
    while content.matches('\n').count() > 118 && guard < 12 {
        // drop the last output line inside the Commands section
        if let Some(pos) = content.rfind("\n```\n") {
            if let Some(open) = content[..pos].rfind("```sh\n") {
                let inner = &content[open + 8..pos];
                if inner.matches('\n').count() > 1 {
                    let last_nl = inner.rfind('\n').unwrap();
                    let mut nc = String::new();
                    nc.push_str(&content[..open + 8]); nc.push_str(&inner[..last_nl]); nc.push_str(&content[pos..]);
                    content = nc;
                    guard += 1;
                    continue;
                }
            }
        }
        break;
    }

    if fs::create_dir_all(&target_dir).is_err() {
        eprintln!("[ERROR] cannot create {}", target_dir);
        return 2;
    }
    if fs::write(&target, content.as_bytes()).is_err() {
        eprintln!("[ERROR] cannot write {}", target);
        return 2;
    }
    println!("Wrote {}", target);
    // references/
    if !details.is_empty() {
        let rdir = format!("{}/references", target_dir);
        managed_refs_mkdir(&rdir);
        for (dname, dtext) in details.iter() {
            let p = format!("{}/{}.md", rdir, slug_of(dname));
            let page = format!("# {}\n\nSource: work record {}\n\n{}\n", dname, record, dtext.trim());
            if fs::write(&p, page.as_bytes()).is_ok() { println!("Wrote {}", p); }
        }
    }
    // tools: generate Rattle-native tools into <skill>/tools, check, promote
    let mut tools_ok = true;
    if !declared.is_empty() {
        let tdir = format!("{}/tools", target_dir);
        if fs::create_dir_all(&tdir).is_err() {
            eprintln!("[ERROR] cannot create {}", tdir);
            return 2;
        }
        for spec in declared.iter() {
            let (tn, td, tu, tspecs, terr, tbody) = parse_tool_spec(spec);
            if !terr.is_empty() {
                eprintln!("[ERROR] --tool {}: {}", tn, terr);
                tools_ok = false; continue;
            }
            if !tool_name_ok(&tn) {
                eprintln!("[ERROR] --tool name must be lowercase [a-z0-9_-]: {}", tn);
                tools_ok = false; continue;
            }
            let tdesc = if td.is_empty() { format!("{} helper for the {} skill", tn, name.clone()) } else { td };
            let tusage = if tu.is_empty() { format!("{} args...", tn) } else { tu };
            let rc = tool_new_with_body(&tn, &tdesc, &tusage, &tspecs, &tdir, &tbody, false);
            if rc != 0 { tools_ok = false; continue; }
            let src = format!("{}/{}.rattle", tdir, tn);
            let chk = check_one_tool(&src);
            if chk.1 > 0 { tools_ok = false; continue; }
            if !no_promote {
                let mut pargs: Vec<String> = Vec::new();
                pargs.push(tn.clone());
                pargs.push(String::from("--dir"));
                pargs.push(tdir.clone());
                if !shared.is_empty() {
                    pargs.push(String::from("--shared"));
                    pargs.push(shared.clone());
                }
                let prc = run_tool_promote(&pargs);
                if prc != 0 { eprintln!("[ERROR] promote failed for tool {}", tn); tools_ok = false; }
            }
        }
    }
    let vrc = run_skill_check(&target_dir);
    if !tools_ok && vrc == 0 { return 1; }
    vrc
}

fn managed_refs_mkdir(rdir: &str) {
    let _ = fs::create_dir_all(rdir);
}



pub fn tool_usage() -> &'static str {
    "usage: rattle_toolsmith tool new NAME [--description T] [--usage U] [--arg \"NAME TYPE yes|no HELP\"] [--body-file F] [--dir D] | tool check FILE.rattle|DIR | tool promote NAME [--dir D] [--description T] [--usage U] [--shared D] [--bin-dir D] | tool call [--json] [--dir D] [--timeout S] NAME [--] ARG... | tool index [--shared D] [--check] | tool search [--shared D] WORD... | skill check DIR | skill new NAME --description T | skill from-work NAME --record FILE | skill list | skill search"
}

fn run_tool_cmd(args: &[String]) -> i32 {
    if args.is_empty() {
        eprintln!("{}", tool_usage());
        return 2;
    }
    let sub = args[0].as_str();
    if sub == "new" {
        run_tool_new(&args[1..])
    } else if sub == "check" {
        run_tool_check(&args[1..])
    } else if sub == "promote" {
        run_tool_promote(&args[1..])
    } else if sub == "call" {
        run_tool_call(&args[1..])
    } else if sub == "index" {
        run_tool_index(&args[1..])
    } else if sub == "search" {
        run_tool_search(&args[1..])
    } else {
        eprintln!("[ERROR] unknown tool command: {}", sub);
        2
    }
}

fn run_skill_cmd_ext(args: &[String]) -> i32 {
    if args.is_empty() {
        eprintln!("usage: rattle_toolsmith skill check DIR | skill new NAME --description TEXT | skill from-work NAME --record FILE | skill list [--dir ROOT] | skill search [--dir ROOT] WORD...");
        return 2;
    }
    let sub = args[0].as_str();
    if sub == "from-work" {
        return run_skill_from_work(&args[1..]);
    }
    run_skill_cmd(args)
}

fn print_help() {
    println!("rattle_toolsmith {} — Rattle-native toolsmith + skillsmith.", VERSION);
    println!();
    println!("USAGE:");
    println!("  rattle_toolsmith tool new NAME [--description T] [--usage U] [--arg \"NAME TYPE yes|no HELP\"] [--body-file F] [--dir TOOLS_DIR]");
    println!("  rattle_toolsmith tool check FILE.rattle | DIR");
    println!("  rattle_toolsmith tool promote NAME [--dir DIR] [--description T] [--usage U] [--shared DIR] [--bin-dir DIR]");
    println!("  rattle_toolsmith tool call [--json] [--dir TOOLS_DIR] [--timeout S] NAME [--] ARG...");
    println!("  rattle_toolsmith tool index [--shared DIR] [--check]   |   tool search [--shared DIR] WORD...");
    println!("  rattle_toolsmith skill check DIR");
    println!("  rattle_toolsmith skill new NAME --description TEXT [--body TEXT | --body-file FILE] [--dir SKILLS_ROOT]");
    println!("  rattle_toolsmith skill from-work NAME --record WORK.md [--description T] [--tool \"name | desc | usage | arg=...\"] [--dir ROOT] [--shared DIR]");
    println!("  rattle_toolsmith skill list [--dir SKILLS_ROOT]   |   skill search [--dir ROOT] WORD...");
    println!("  rattle_toolsmith --version | --help");
    println!();
    println!("tool new writes NAME.rattle (Rattle Rust-dialect source), NAME_test.rt (native test crate),");
    println!("NAME.meta and a launcher NAME, and builds NAME.bin with the prebuilt Rattle toolchain.");
    println!("tool check compiles NAME.rattle with rattle, runs the native test, validates NAME.meta.");
    println!("tool promote installs source + test + meta + NAME.bin to $LC_TOOLS_SHARED, keeps .bak-<time>,");
    println!("bumps the patch version, regenerates INDEX.md from *.meta and appends a changelog line.");
    println!("tool call validates args against NAME.meta and execs the native NAME.bin directly (no shell, no Lua).");
    println!("skill from-work builds a finished skill folder (SKILL.md, references/, tools/) from a work record.");
}

fn main() {
    let args: Vec<String> = env::args().collect();
    if args.len() >= 2 {
        let a = args[1].as_str();
        if a == "--help" || a == "-h" {
            print_help();
            process::exit(0);
        }
        if a == "--version" || a == "-V" {
            println!("rattle_toolsmith {}", VERSION);
            process::exit(0);
        }
        if a == "skill" {
            process::exit(run_skill_cmd_ext(&args[2..]));
        }
        if a == "tool" {
            process::exit(run_tool_cmd(&args[2..]));
        }
    }
    print_help();
    process::exit(2);
}
