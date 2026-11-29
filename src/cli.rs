use crate::consts::APP_VERSION;
use crate::version;

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct CliArgs {
    pub once: bool,
    pub diagnostics: bool,
    pub hidden: bool,
    pub version: bool,
    pub help: bool,
    /// Служебный флаг установщика: включить автозапуск и выйти.
    pub enable_autostart: bool,
    /// Служебный флаг деинсталлятора: выключить автозапуск и выйти.
    pub disable_autostart: bool,
    pub unknown: Vec<String>,
}

pub enum Command {
    PrintVersion,
    PrintHelp,
    Run(CliArgs),
}

pub fn parse<I, S>(args: I) -> Command
where
    I: IntoIterator<Item = S>,
    S: Into<String>,
{
    let mut parsed = CliArgs::default();
    for raw in args.into_iter().map(Into::into) {
        let value = raw.trim();
        match value {
            "--once" => parsed.once = true,
            "--diagnostics" => parsed.diagnostics = true,
            "--hidden" => parsed.hidden = true,
            "--enable-autostart" => parsed.enable_autostart = true,
            "--disable-autostart" => parsed.disable_autostart = true,
            "--version" | "-V" => parsed.version = true,
            "--help" | "-h" | "/?" => parsed.help = true,
            "" => {}
            other => parsed.unknown.push(other.to_string()),
        }
    }
    if parsed.version {
        Command::PrintVersion
    } else if parsed.help {
        Command::PrintHelp
    } else {
        Command::Run(parsed)
    }
}

pub fn version_line() -> String {
    format!("{APP_VERSION} (beta: {})", version::is_beta(APP_VERSION))
}

pub fn help_text() -> String {
    format!(
        "\
Actify-rs {APP_VERSION} — нативная переработка Actify на Rust
Автор переработки: peshk0v
Оригинальный Actify: goshkow, MIT License

Использование: actify-rs [ОПЦИИ]

  --once          прочитать медиа-сессию один раз и вывести JSON, затем выйти
  --diagnostics   собрать диагностику (версия, SMTC, конфиг, Discord) и выйти
  --hidden        запуск без окна (для автозапуска в трее)
  --enable-autostart   включить автозапуск и выйти (используется установщиком)
  --disable-autostart  выключить автозапуск и выйти (используется деинсталлятором)
  --version, -V   вывести версию
  --help, -h      показать эту справку"
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_known_flags() {
        let Command::Run(args) = parse(["--once", "--diagnostics", "--hidden"]) else {
            panic!("expected run command");
        };
        assert!(args.once);
        assert!(args.diagnostics);
        assert!(args.hidden);
        assert!(!args.version);
        assert!(args.unknown.is_empty());
    }

    #[test]
    fn version_has_priority_and_short_alias() {
        assert!(matches!(parse(["--hidden", "--version"]), Command::PrintVersion));
        assert!(matches!(parse(["-V"]), Command::PrintVersion));
    }

    #[test]
    fn help_and_unknown_arguments() {
        assert!(matches!(parse(["--help"]), Command::PrintHelp));
        let Command::Run(args) = parse(["--nope", "--once"]) else {
            panic!("expected run command");
        };
        assert_eq!(args.unknown, vec!["--nope".to_string()]);
        assert!(args.once);
    }

    #[test]
    fn parses_autostart_service_flags() {
        let Command::Run(args) = parse(["--enable-autostart"]) else {
            panic!("expected run command");
        };
        assert!(args.enable_autostart);
        assert!(!args.disable_autostart);
        let Command::Run(args) = parse(["--disable-autostart"]) else {
            panic!("expected run command");
        };
        assert!(args.disable_autostart);
    }

    #[test]
    fn help_text_mentions_attribution_and_flags() {
        let text = help_text();
        for needle in ["peshk0v", "goshkow", "MIT", "--once", "--diagnostics", "--hidden"] {
            assert!(text.contains(needle), "missing {needle}");
        }
        assert!(version_line().contains(env!("CARGO_PKG_VERSION")));
    }

    #[test]
    fn empty_arguments_start_normal_run() {
        let Command::Run(args) = parse(Vec::<String>::new()) else {
            panic!("expected run command");
        };
        assert_eq!(args, CliArgs::default());
    }
}
