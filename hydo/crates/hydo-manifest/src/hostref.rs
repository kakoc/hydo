//! Whether a text names a service as a host (Milestone 435's matcher of the Compose import,
//! moved here in Milestone 526, tentative number). The import reads it to start a service after
//! the services its environment and command name, and the host controller reads it to know which
//! services a restarted service waits for in a manifest without `depends_on:`.

/// The words of a key or a flag that say that its value is a host.
const HOST_WORDS: &[&str] = &[
    "host", "addr", "server", "endpoint", "broker", "url", "uri", "peer", "node", "join",
    "connect", "upstream",
];

/// Whether a key (`MYSQL_HOST`) or a flag (`--retry-join`, `-h`) names a host.
pub fn host_key(k: &str) -> bool {
    let k = k.to_ascii_lowercase();
    HOST_WORDS.iter().any(|w| k.contains(w)) || k == "-h"
}

/// Whether `text` names the host `name`: the name between characters that a host name does not
/// have, after `//` or `@`, after a key or a flag that names a host and `=` (`--host=db`), or
/// before `:<port>`. With `whole`, a text that is just the name names it too. `mongodb://` is a
/// scheme, not a host, and `MYSQL_DATABASE=wordpress` names a database.
pub fn names_host(text: &str, name: &str, whole: bool) -> bool {
    if name.is_empty() {
        return false;
    }
    if whole && text.trim() == name {
        return true;
    }
    let host_char = |c: u8| c.is_ascii_alphanumeric() || matches!(c, b'.' | b'-' | b'_');
    let b = text.as_bytes();
    let mut from = 0;
    while let Some(i) = text[from..].find(name).map(|i| i + from) {
        from = i + 1;
        let end = i + name.len();
        let prev = if i > 0 { Some(b[i - 1]) } else { None };
        let next = b.get(end).copied();
        if prev.is_some_and(host_char) || next.is_some_and(host_char) {
            continue;
        }
        if text[end..].starts_with("://") {
            continue;
        }
        let port = next == Some(b':') && b.get(end + 1).is_some_and(u8::is_ascii_digit);
        let key = prev == Some(b'=') && {
            let head = &text[..i - 1];
            let k = head
                .rfind(|c: char| c.is_whitespace() || c == ',' || c == ';')
                .map(|k| k + 1)
                .unwrap_or(0);
            host_key(&head[k..])
        };
        let url = prev == Some(b'/') && i >= 2 && b[i - 2] == b'/';
        if port || key || url || prev == Some(b'@') {
            return true;
        }
    }
    false
}

/// Milestone 526 (tentative number): whether a shell command line names the host `name`: as
/// [`names_host`] does, or as the word after a flag that names a host (`--peer db`, `-h db`).
pub fn command_names_host(text: &str, name: &str) -> bool {
    if names_host(text, name, false) {
        return true;
    }
    let words: Vec<&str> = text.split_whitespace().collect();
    words.windows(2).any(|w| {
        w[0].starts_with('-')
            && host_key(w[0])
            && names_host(w[1].trim_matches(|c| c == '"' || c == '\''), name, true)
    })
}

/// Milestone 526: whether a text names the local port `port` (`127.0.0.1:5432`,
/// `localhost:5432`, or the two words `127.0.0.1 6379` as in Redis's `--replicaof`), as a
/// client on the guest's own loopback network reaches a service.
pub fn names_local_port(text: &str, port: &str) -> bool {
    if port.is_empty() || !port.bytes().all(|b| b.is_ascii_digit()) {
        return false;
    }
    let words: Vec<&str> = text.split_whitespace().collect();
    if words
        .windows(2)
        .any(|w| matches!(w[0], "127.0.0.1" | "localhost") && w[1] == port)
    {
        return true;
    }
    ["127.0.0.1:", "localhost:"].iter().any(|h| {
        let pat = format!("{h}{port}");
        text.match_indices(&pat).any(|(i, _)| {
            let end = i + pat.len();
            !text[end..].starts_with(|c: char| c.is_ascii_digit())
                && !text[..i].ends_with(|c: char| c.is_ascii_alphanumeric() || c == '.')
        })
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_command_names_a_host_after_a_flag() {
        assert!(command_names_host("server --peer db --x 1", "db"));
        assert!(command_names_host("cli -h 'db' ping", "db"));
        assert!(command_names_host("app --db=postgres://u@db:5432/x", "db"));
        assert!(!command_names_host("app --data /var/lib/db", "db"));
        assert!(!command_names_host("app --name db", "db"));
    }

    #[test]
    fn a_text_names_a_local_port() {
        assert!(names_local_port(
            "redis-cli -u redis://127.0.0.1:6379/0",
            "6379"
        ));
        assert!(names_local_port(
            "DATABASE_URL=postgres://u@localhost:5432/x",
            "5432"
        ));
        assert!(!names_local_port("127.0.0.1:63790", "6379"));
        assert!(!names_local_port("10.127.0.1:6379", "6379"));
        assert!(!names_local_port("127.0.0.1:6379", ""));
        assert!(names_local_port(
            "redis-server --port 6381 --replicaof 127.0.0.1 6379",
            "6379"
        ));
        assert!(!names_local_port(
            "redis-server --port 6381 --replicaof 127.0.0.1 6379",
            "6381"
        ));
    }
}
