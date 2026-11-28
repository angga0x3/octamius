//! `~/.ssh/config` parser.
//!
//! Follows OpenSSH's evaluation rules that actually matter for an importer:
//!
//! * directives are case insensitive, `Key=Value` and `Key Value` both parse
//! * the first obtained value for an option wins, so `Host *` defaults placed
//!   at the end of the file must not override earlier, specific blocks
//! * a `Host` line matches when any positive pattern matches and no negated
//!   pattern does
//! * `Include` and `Match` are reported instead of silently ignored
//!
//! CRLF is handled, because the file comes from Windows half the time.

use std::path::PathBuf;

use lintas_core::Host;

#[derive(Clone, Debug, PartialEq, Eq)]
enum Pattern {
    Positive(String),
    Negative(String),
}

#[derive(Clone, Debug)]
struct Block {
    patterns: Vec<Pattern>,
    directives: Vec<(String, String)>,
    /// `Match` blocks are skipped: their conditions depend on runtime state
    /// (exec, canonical, final) that an importer cannot evaluate.
    skipped: bool,
}

/// Result of parsing one file. `includes` are returned so the caller can read
/// them (or refuse to) instead of the parser reaching into the filesystem.
#[derive(Clone, Debug, Default)]
pub struct SshConfig {
    blocks: Vec<Block>,
    pub includes: Vec<PathBuf>,
    pub warnings: Vec<String>,
}

impl SshConfig {
    pub fn aliases(&self) -> Vec<String> {
        let mut out: Vec<String> = Vec::new();
        for block in &self.blocks {
            if block.skipped {
                continue;
            }
            for pattern in &block.patterns {
                if let Pattern::Positive(name) = pattern {
                    if !name.contains(['*', '?']) && name != "*" && !out.contains(name) {
                        out.push(name.clone());
                    }
                }
            }
        }
        out
    }

    /// Merges every block that matches `alias` into one host, first value wins.
    pub fn resolve(&self, alias: &str) -> ResolvedHost {
        let mut resolved = ResolvedHost {
            alias: alias.to_string(),
            hostname: None,
            user: None,
            port: None,
            identity_files: Vec::new(),
            proxy_jump: Vec::new(),
            proxy_command: None,
            forward_agent: None,
        };

        for block in &self.blocks {
            if block.skipped || !block_matches(&block.patterns, alias) {
                continue;
            }
            for (key, value) in &block.directives {
                match key.as_str() {
                    "hostname" => {
                        resolved
                            .hostname
                            .get_or_insert_with(|| strip_quotes(value).to_string());
                    }
                    "user" => {
                        resolved
                            .user
                            .get_or_insert_with(|| strip_quotes(value).to_string());
                    }
                    "port" => {
                        if resolved.port.is_none() {
                            match value.parse::<u16>() {
                                Ok(port) if port > 0 => resolved.port = Some(port),
                                _ => {}
                            }
                        }
                    }
                    "identityfile" => {
                        let path = strip_quotes(value).to_string();
                        if !resolved.identity_files.contains(&path) {
                            resolved.identity_files.push(path);
                        }
                    }
                    "proxyjump" => {
                        if resolved.proxy_jump.is_empty()
                            && !matches!(value.as_str(), "none" | "NONE")
                        {
                            resolved.proxy_jump = value
                                .split(',')
                                .map(|hop| strip_quotes(hop.trim()).to_string())
                                .filter(|hop| !hop.is_empty())
                                .collect();
                        }
                    }
                    "proxycommand" => {
                        if resolved.proxy_command.is_none() && value != "none" {
                            resolved.proxy_command = Some(strip_quotes(value).to_string());
                        }
                    }
                    "forwardagent" if resolved.forward_agent.is_none() => {
                        resolved.forward_agent = Some(value.eq_ignore_ascii_case("yes"));
                    }
                    _ => {}
                }
            }
        }

        resolved
    }

    /// Every resolvable alias as a domain host, ready to be shown in a preview
    /// list before the user confirms an import.
    pub fn import_preview(&self) -> Vec<Host> {
        self.aliases()
            .iter()
            .map(|alias| self.resolve(alias).to_host())
            .collect()
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ResolvedHost {
    pub alias: String,
    pub hostname: Option<String>,
    pub user: Option<String>,
    pub port: Option<u16>,
    pub identity_files: Vec<String>,
    pub proxy_jump: Vec<String>,
    pub proxy_command: Option<String>,
    pub forward_agent: Option<bool>,
}

impl ResolvedHost {
    pub fn effective_hostname(&self) -> &str {
        self.hostname.as_deref().unwrap_or(&self.alias)
    }

    pub fn effective_port(&self) -> u16 {
        self.port.unwrap_or(22)
    }

    pub fn to_host(&self) -> Host {
        let mut host = Host::new(&self.alias, self.effective_hostname());
        host.port = self.effective_port();
        host.username = self.user.clone();
        if !self.identity_files.is_empty() {
            host.options.notes = Some(format!("IdentityFile {}", self.identity_files.join(" ")));
        }
        if let Some(command) = &self.proxy_command {
            // ProxyCommand has no home in the typed model yet; keeping it in
            // notes would silently drop it on export, so surface it as a tag for
            // the import summary instead.
            host.tags.push(format!("proxycommand:{command}"));
        }
        if !self.proxy_jump.is_empty() {
            host.tags
                .push(format!("proxyjump:{}", self.proxy_jump.join(",")));
        }
        host
    }
}

pub fn parse_ssh_config(text: &str) -> SshConfig {
    let mut config = SshConfig::default();
    let mut current: Option<Block> = None;
    let mut match_depth_skipping = false;

    for (index, raw_line) in text.lines().enumerate() {
        let line_no = index + 1;
        let line = raw_line.trim_end_matches('\r');
        let tokens = tokenize(line);
        if tokens.is_empty() {
            continue;
        }
        let key = tokens[0].to_ascii_lowercase();
        let value = tokens[1..].join(" ");

        match key.as_str() {
            "host" => {
                if let Some(block) = current.take() {
                    config.blocks.push(block);
                }
                let patterns: Vec<Pattern> = tokens[1..]
                    .iter()
                    .filter(|token| !token.is_empty())
                    .map(|token| {
                        if let Some(negated) = token.strip_prefix('!') {
                            Pattern::Negative(strip_quotes(negated).to_string())
                        } else {
                            Pattern::Positive(strip_quotes(token).to_string())
                        }
                    })
                    .collect();
                if patterns.is_empty() {
                    config
                        .warnings
                        .push(format!("line {line_no}: Host without a pattern ignored"));
                    match_depth_skipping = true;
                    current = None;
                    continue;
                }
                match_depth_skipping = false;
                current = Some(Block {
                    patterns,
                    directives: Vec::new(),
                    skipped: false,
                });
            }
            "match" => {
                if let Some(block) = current.take() {
                    config.blocks.push(block);
                }
                match_depth_skipping = true;
                config.warnings.push(format!(
                    "line {line_no}: Match block skipped, conditions cannot be evaluated on import"
                ));
            }
            "include" => {
                for path in tokens[1..].iter() {
                    config.includes.push(PathBuf::from(strip_quotes(path)));
                }
                if tokens.len() < 2 {
                    config
                        .warnings
                        .push(format!("line {line_no}: Include without a path"));
                }
            }
            _ => {
                if match_depth_skipping {
                    continue;
                }
                match current.as_mut() {
                    Some(block) => block.directives.push((key, value)),
                    None => config.warnings.push(format!(
                        "line {line_no}: `{key}` appears before any Host block, ignored"
                    )),
                }
            }
        }
    }
    if let Some(block) = current.take() {
        config.blocks.push(block);
    }
    config
}

fn block_matches(patterns: &[Pattern], alias: &str) -> bool {
    let mut positive_hit = false;
    for pattern in patterns {
        match pattern {
            Pattern::Positive(p) => {
                if glob_match(p, alias) {
                    positive_hit = true;
                }
            }
            Pattern::Negative(p) => {
                if glob_match(p, alias) {
                    return false;
                }
            }
        }
    }
    positive_hit
}

/// `*` and `?` only, matching OpenSSH. Written iteratively so a pathological
/// pattern cannot blow the stack during a fuzzing run.
fn glob_match(pattern: &str, text: &str) -> bool {
    let p: Vec<char> = pattern.chars().collect();
    let t: Vec<char> = text.chars().collect();
    let (mut pi, mut ti) = (0usize, 0usize);
    let mut star: Option<usize> = None;
    let mut star_ti = 0usize;

    while ti < t.len() {
        if pi < p.len() && (p[pi] == '?' || p[pi] == t[ti]) {
            pi += 1;
            ti += 1;
        } else if pi < p.len() && p[pi] == '*' {
            star = Some(pi);
            star_ti = ti;
            pi += 1;
        } else if let Some(star_pi) = star {
            pi = star_pi + 1;
            star_ti += 1;
            ti = star_ti;
        } else {
            return false;
        }
    }
    while pi < p.len() && p[pi] == '*' {
        pi += 1;
    }
    pi == p.len()
}

fn strip_quotes(value: &str) -> &str {
    let trimmed = value.trim();
    if trimmed.len() >= 2 {
        let bytes = trimmed.as_bytes();
        if (bytes[0] == b'"' && bytes[trimmed.len() - 1] == b'"')
            || (bytes[0] == b'\'' && bytes[trimmed.len() - 1] == b'\'')
        {
            return &trimmed[1..trimmed.len() - 1];
        }
    }
    trimmed
}

fn tokenize(line: &str) -> Vec<String> {
    let mut tokens = Vec::new();
    let mut current = String::new();
    let mut quote: Option<char> = None;
    let mut chars = line.chars().peekable();

    while let Some(c) = chars.next() {
        match quote {
            Some(q) => {
                if c == q {
                    quote = None;
                } else if c == '\\' && q == '"' && matches!(chars.peek(), Some('"') | Some('\\')) {
                    // OpenSSH only escapes `"` and `\` inside quotes; a Windows
                    // path like C:\Program Files keeps its separators.
                    if let Some(next) = chars.next() {
                        current.push(next);
                    }
                } else {
                    current.push(c);
                }
            }
            None => match c {
                '#' => break,
                '"' | '\'' => quote = Some(c),
                '=' => {
                    if !current.is_empty() {
                        tokens.push(std::mem::take(&mut current));
                    }
                }
                c if c.is_whitespace() => {
                    if !current.is_empty() {
                        tokens.push(std::mem::take(&mut current));
                    }
                }
                _ => current.push(c),
            },
        }
    }
    if !current.is_empty() {
        tokens.push(current);
    }
    tokens
}

/// Expands the `%` tokens OpenSSH allows in `ProxyCommand` and `IdentityFile`.
pub fn expand_tokens(
    value: &str,
    alias: &str,
    hostname: &str,
    port: u16,
    user: Option<&str>,
) -> String {
    let mut out = String::with_capacity(value.len());
    let mut chars = value.chars().peekable();
    while let Some(c) = chars.next() {
        if c != '%' {
            out.push(c);
            continue;
        }
        match chars.next() {
            Some('h') => out.push_str(hostname),
            Some('n') => out.push_str(alias),
            Some('p') => out.push_str(&port.to_string()),
            Some('r') => out.push_str(user.unwrap_or("")),
            Some('%') => out.push('%'),
            Some(other) => {
                out.push('%');
                out.push(other);
            }
            None => out.push('%'),
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    const SAMPLE: &str = r#"
# global defaults at the top
Host *
    ServerAliveInterval 30
    User kartika

Host web-01 web-02
    HostName 10.0.0.5
    IdentityFile ~/.ssh/id_ed25519
    Port 2222

Host db-*
    HostName %h.internal
    User dba
    ProxyJump bastion

Host bastion !bastion.invalid
    HostName bastion.example.com

Host *
    User should-not-win
"#;

    #[test]
    fn parses_aliases_without_wildcards() {
        let config = parse_ssh_config(SAMPLE);
        assert_eq!(config.aliases(), vec!["web-01", "web-02", "bastion"]);
    }

    #[test]
    fn first_obtained_value_wins() {
        let config = parse_ssh_config(SAMPLE);
        let host = config.resolve("web-01");
        assert_eq!(host.user.as_deref(), Some("kartika"));
        assert_eq!(host.effective_hostname(), "10.0.0.5");
        assert_eq!(host.effective_port(), 2222);
    }

    #[test]
    fn first_value_wins_even_against_a_later_specific_block() {
        // OpenSSH semantics, not a bug: a `Host *` block placed first does win.
        // This is why the conventional advice is to put `Host *` last, which the
        // `should-not-win` block in SAMPLE exercises.
        let config = parse_ssh_config(SAMPLE);
        assert_eq!(config.resolve("db-01").user.as_deref(), Some("kartika"));
        assert_eq!(config.resolve("web-01").user.as_deref(), Some("kartika"));
    }

    #[test]
    fn negation_excludes_an_alias_from_a_block() {
        let config = parse_ssh_config(SAMPLE);
        let host = config.resolve("bastion.invalid");
        assert_eq!(host.hostname, None, "negated pattern must not apply");
    }

    #[test]
    fn crlf_input_parses_the_same_as_lf() {
        let crlf = SAMPLE.replace('\n', "\r\n");
        assert_eq!(
            parse_ssh_config(&crlf).resolve("web-02"),
            parse_ssh_config(SAMPLE).resolve("web-02")
        );
    }

    #[test]
    fn host_equal_value_syntax_is_accepted() {
        let config = parse_ssh_config("Host x\n  HostName=x.example.com\n  Port=2200\n");
        let host = config.resolve("x");
        assert_eq!(host.hostname.as_deref(), Some("x.example.com"));
        assert_eq!(host.effective_port(), 2200);
    }

    #[test]
    fn match_blocks_are_reported_and_skipped() {
        let config =
            parse_ssh_config("Host a\n  User a\nMatch exec \"true\"\n  User b\nHost c\n  User c\n");
        assert!(config.warnings.iter().any(|w| w.contains("Match")));
        assert_eq!(config.resolve("c").user.as_deref(), Some("c"));
    }

    #[test]
    fn includes_are_collected_not_followed() {
        let config =
            parse_ssh_config("Include ~/.ssh/config.d/*\nHost a\n  HostName a.example.com\n");
        assert_eq!(config.includes.len(), 1);
        assert_eq!(config.includes[0], PathBuf::from("~/.ssh/config.d/*"));
    }

    #[test]
    fn quoted_values_survive_tokenizing() {
        let config = parse_ssh_config(
            "Host q\n  ProxyCommand \"C:\\Program Files\\OpenSSH\\plink.exe\" -nc %h:%p\n  HostName q.example.com\n",
        );
        let host = config.resolve("q");
        assert_eq!(
            host.proxy_command.as_deref(),
            Some("C:\\Program Files\\OpenSSH\\plink.exe -nc %h:%p")
        );
    }

    #[test]
    fn invalid_port_is_ignored_rather_than_defaulting_for_the_whole_host() {
        let config = parse_ssh_config("Host p\n  Port 99999\n  HostName p.example.com\n");
        assert_eq!(config.resolve("p").effective_port(), 22);
    }

    #[test]
    fn identity_files_accumulate() {
        let config =
            parse_ssh_config("Host k\n  IdentityFile ~/.ssh/a\nHost k\n  IdentityFile ~/.ssh/b\n");
        let host = config.resolve("k");
        assert_eq!(host.identity_files, vec!["~/.ssh/a", "~/.ssh/b"]);
    }

    #[test]
    fn proxyjump_parses_as_a_hop_list() {
        let config = parse_ssh_config("Host j\n  ProxyJump a,b:2222\n");
        assert_eq!(config.resolve("j").proxy_jump, vec!["a", "b:2222"]);
    }

    #[test]
    fn wildcard_matching_handles_pathological_patterns() {
        assert!(glob_match("*a*b*c", "xxaxxbxxc"));
        assert!(!glob_match("*a*b*c", "xxaxxc"));
        assert!(glob_match("db-?", "db-1"));
        assert!(!glob_match("db-?", "db-12"));
        let hurt = "*".repeat(10_000);
        assert!(glob_match(&hurt, "x"));
    }

    #[test]
    fn token_expansion_matches_openssh() {
        assert_eq!(
            expand_tokens(
                "ssh -W %h:%p %r@%n %%",
                "jump",
                "10.0.0.1",
                2222,
                Some("ops")
            ),
            "ssh -W 10.0.0.1:2222 ops@jump %"
        );
    }

    #[test]
    fn preview_produces_one_host_per_alias() {
        let preview = parse_ssh_config(SAMPLE).import_preview();
        assert_eq!(preview.len(), 3);
        assert!(
            preview
                .iter()
                .any(|h| h.label == "web-01" && h.hostname == "10.0.0.5")
        );
    }
}
