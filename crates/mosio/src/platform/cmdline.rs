//! Windows command-line quoting. A Windows process receives one string, and the MSVC runtime (as well as
//! `CommandLineToArgvW`) splits it back into argv. `quote` produces text that splits back into exactly the given
//! arguments. It is a pure function, so it is tested on every OS.

/// Append `arg` to `out` quoted so that the MSVC argv parser yields it unchanged.
pub fn push_arg(out: &mut String, arg: &str) {
    if !out.is_empty() {
        out.push(' ');
    }
    if !arg.is_empty() && !arg.contains([' ', '\t', '\n', '\x0b', '"']) {
        out.push_str(arg);
        return;
    }
    out.push('"');
    let mut backslashes = 0usize;
    for c in arg.chars() {
        match c {
            '\\' => backslashes += 1,
            '"' => {
                // every backslash before a quote is doubled, and the quote itself is escaped
                out.extend(std::iter::repeat_n('\\', backslashes * 2 + 1));
                out.push('"');
                backslashes = 0;
            }
            _ => {
                out.extend(std::iter::repeat_n('\\', backslashes));
                out.push(c);
                backslashes = 0;
            }
        }
    }
    // backslashes before the closing quote are doubled so the quote stays a delimiter
    out.extend(std::iter::repeat_n('\\', backslashes * 2));
    out.push('"');
}

/// The whole command line for `program` followed by `args`.
pub fn quote<'a>(program: &str, args: impl IntoIterator<Item = &'a str>) -> String {
    let mut s = String::new();
    push_arg(&mut s, program);
    for a in args {
        push_arg(&mut s, a);
    }
    s
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The MSVC runtime's argv splitting rules (2008+), for checking `quote` round-trips.
    fn split(cmd: &str) -> Vec<String> {
        let (mut args, mut cur, mut in_quotes, mut have) = (Vec::new(), String::new(), false, false);
        let chars: Vec<char> = cmd.chars().collect();
        let mut i = 0;
        while i < chars.len() {
            let c = chars[i];
            if c == '\\' {
                let start = i;
                while i < chars.len() && chars[i] == '\\' {
                    i += 1;
                }
                let n = i - start;
                if i < chars.len() && chars[i] == '"' {
                    cur.extend(std::iter::repeat_n('\\', n / 2));
                    if n % 2 == 1 {
                        cur.push('"');
                        i += 1;
                    }
                } else {
                    cur.extend(std::iter::repeat_n('\\', n));
                }
                have = true;
                continue;
            }
            if c == '"' {
                if in_quotes && chars.get(i + 1) == Some(&'"') {
                    cur.push('"');
                    i += 2;
                    continue;
                }
                in_quotes = !in_quotes;
                have = true;
            } else if (c == ' ' || c == '\t') && !in_quotes {
                if have {
                    args.push(std::mem::take(&mut cur));
                    have = false;
                }
            } else {
                cur.push(c);
                have = true;
            }
            i += 1;
        }
        if have {
            args.push(cur);
        }
        args
    }

    #[test]
    fn every_argument_round_trips() {
        let args = [
            "--headless",
            "",
            "a b",
            r#"say "hi""#,
            r"C:\Program Files\x\",
            r"C:\dir\",
            r"back\\slash",
            r#"tail\"#,
            r#"q\"x"#,
            "--proxy-bypass-list=<-loopback>;127.0.0.1:5",
            "--host-resolver-rules=MAP * ~NOTFOUND , EXCLUDE 127.0.0.1",
            "tab\there",
        ];
        let line = quote(r"C:\Users\me\AppData\Local\mosio\chrome\chrome-headless-shell.exe", args);
        let got = split(&line);
        assert_eq!(got[0], r"C:\Users\me\AppData\Local\mosio\chrome\chrome-headless-shell.exe");
        assert_eq!(&got[1..], &args.map(String::from));
    }

    #[test]
    fn plain_arguments_are_not_quoted() {
        assert_eq!(quote("chrome.exe", ["--a=1", "--b"]), "chrome.exe --a=1 --b");
        assert_eq!(quote("x", [""]), r#"x """#);
    }
}
