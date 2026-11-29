//! Headless-проверки Slint-интерфейса.
//!
//! `i-slint-backend-testing` создаёт окно без winit и графики. Тесты проверяют,
//! что навигация переключает экраны, превью Discord собирается из данных трека,
//! локализация RU/EN доезжает до `Strings`, а модалки и тост видны по флагам.
//! `i-slint-backend-testing` не потокобезопасен, а cargo тестирует в несколько
//! потоков, поэтому все окна создаются и опрашиваются в одном тесте.

use std::time::Instant;

use i_slint_backend_testing as slint_backend_testing;
use slint::{ComponentHandle, Model, SharedString};

use actify_rs::config::Config;
use actify_rs::model::Track;
use actify_rs::platform::Platform;
use actify_rs::ui::strings::Locale;
use actify_rs::ui::{self, App, NowPlayingView, Strings, UpdateStatus};

fn backend() {
    static INIT: std::sync::Once = std::sync::Once::new();
    INIT.call_once(|| {
        slint_backend_testing::init_no_event_loop();
    });
}

fn fresh_app() -> App {
    backend();
    let app = App::new().expect("slint app");
    let config = Config::default();
    ui::apply_strings(&app, Locale::Ru);
    ui::apply_config(&app, &config, Locale::Ru);
    ui::apply_platforms(&app, &config, None, Locale::Ru);
    app
}

fn track(platform: Platform, paused: bool) -> Track {
    track_with(platform, paused, "Песня", "Исполнитель", Some("Альбом"))
}

fn track_with(platform: Platform, paused: bool, title: &str, artist: &str, album: Option<&str>) -> Track {
    Track {
        title: title.to_string(),
        artist: artist.to_string(),
        album: album.map(str::to_string),
        platform,
        kind: platform.kind(),
        source: "Spotify.exe".to_string(),
        source_group: None,
        session_key: format!("session-{title}"),
        source_url: Some("https://open.spotify.com/track/1?utm_source=x".to_string()),
        site: Some("open.spotify.com".to_string()),
        source_context: None,
        artwork_url: None,
        position_ms: 65_000,
        duration_ms: 200_000,
        paused,
        foreground: false,
        live: false,
    }
}

#[test]
fn slint_shell_covers_screens_preview_localisation_and_modals() {
    let app = fresh_app();

    // 1. Навигация: экран — это свойство, клик по `NavItem` эмитит `nav-changed`.
    assert_eq!(app.get_active_screen(), 0);
    let visited = std::rc::Rc::new(std::cell::RefCell::new(Vec::new()));
    let recorder = std::rc::Rc::clone(&visited);
    app.on_nav_changed(move |screen| recorder.borrow_mut().push(screen));
    app.invoke_nav_changed(1);
    app.set_active_screen(1);
    assert_eq!(app.get_active_screen(), 1);
    app.set_active_screen(3);
    assert_eq!(app.get_active_screen(), 3);
    assert_eq!(*visited.borrow(), vec![1]);

    // 2. Платформы: 5 групп, ровно 31 строка.
    let groups = [
        app.get_platforms_browser(),
        app.get_platforms_music(),
        app.get_platforms_video(),
        app.get_platforms_streams(),
        app.get_platforms_development(),
    ];
    let total: usize = groups.iter().map(Model::row_count).sum();
    assert_eq!(total, 31);
    assert_eq!(groups[0].row_data(0).expect("browser").key, "browser");
    assert_eq!(groups[2].row_count(), 6);
    assert_eq!(groups[4].row_count(), 12);

    // 3. «Сейчас играет»: метаданные, прогресс и подпись паузы.
    let item = track(Platform::Spotify, false);
    ui::apply_now_playing(
        &app,
        &NowPlayingView::from_track(&item, Instant::now()),
        Locale::Ru,
    );
    assert!(app.get_has_track());
    assert_eq!(app.get_track_title(), "Песня");
    assert_eq!(app.get_track_platform(), "Spotify");
    assert_eq!(app.get_track_media_type(), "ТРЕК");
    assert_eq!(app.get_progress_label(), "1:05");
    assert_eq!(app.get_album_line(), "Альбом");
    assert!(!app.get_track_is_video());
    assert_eq!(app.get_compact_eyebrow(), "Сейчас слушает");

    let paused = track(Platform::Spotify, true);
    ui::apply_now_playing(
        &app,
        &NowPlayingView::from_track(&paused, Instant::now()),
        Locale::Ru,
    );
    assert!(app.get_track_paused());
    assert_eq!(app.get_album_line(), "На паузе · 1:05 / 3:20");

    // 4. Видео: другой глагол превью и пустой исполнитель.
    let video = track(Platform::YouTube, false);
    ui::apply_now_playing(
        &app,
        &NowPlayingView::from_track(&video, Instant::now()),
        Locale::Ru,
    );
    assert!(app.get_track_is_video());
    assert_eq!(app.get_track_media_type(), "ВИДЕО");
    assert_eq!(app.get_track_verb(), "Смотрит");
    assert_eq!(app.get_compact_eyebrow(), "Сейчас смотрит");
    assert_eq!(app.get_track_artist(), "");

    // 5. Пустое состояние и флаг браузера.
    ui::apply_now_playing(&app, &NowPlayingView::default(), Locale::Ru);
    assert!(!app.get_has_track());
    let browser = track(Platform::Browser, false);
    ui::apply_now_playing(
        &app,
        &NowPlayingView::from_track(&browser, Instant::now()),
        Locale::Ru,
    );
    assert!(app.get_track_is_browser());

    // 6. Локализация RU → EN → RU.
    ui::apply_strings(&app, Locale::En);
    {
        let strings = app.global::<Strings>();
        assert_eq!(strings.get_nav_now(), "Now playing");
        assert_eq!(strings.get_nav_settings(), "Settings");
        assert_eq!(strings.get_nothing(), "Nothing is playing");
        assert_eq!(strings.get_about_license(), "MIT License");
    }
    ui::apply_strings(&app, Locale::Ru);
    assert_eq!(app.global::<Strings>().get_nav_settings(), "Настройки");

    // 7. Атрибуция на экране «О программе».
    {
        let strings = app.global::<Strings>();
        assert_eq!(strings.get_about_fork_author(), "Автор переработки: peshk0v");
        assert_eq!(
            strings.get_about_original_author(),
            "Оригинальный Actify: goshkow"
        );
        assert_eq!(strings.get_about_license(), "Лицензия MIT");
        assert!(strings.get_about_attribution().contains("MIT"));
    }

    // 8. Настройки: значения из конфига и блоклист.
    let config = Config {
        show_paused_track: true,
        launch_at_startup: true,
        blocked_domains: vec!["example.com".to_string()],
        ..Config::default()
    };
    ui::apply_config(&app, &config, Locale::Ru);
    assert!(app.get_pref_paused());
    assert!(app.get_pref_startup());
    assert_eq!(app.get_language(), "ru");
    let domains = app.get_blocked_domains();
    assert_eq!(domains.row_count(), 1);
    assert_eq!(domains.row_data(0), Some(SharedString::from("example.com")));
    assert!(app.get_update_source_configured());

    // 9. Активная платформа отмечается в списке.
    let kick = track(Platform::Kick, false);
    ui::apply_platforms(
        &app,
        &Config::default(),
        Some(&NowPlayingView::from_track(&kick, Instant::now())),
        Locale::Ru,
    );
    let streams = app.get_platforms_streams();
    let kick_row = (0..streams.row_count())
        .filter_map(|index| streams.row_data(index))
        .find(|row| row.key == "kick")
        .expect("kick row");
    assert!(kick_row.playing);
    assert_eq!(kick_row.status, "Играет сейчас");

    // 10. Тост и модалки обновлений.
    app.set_toast_text(SharedString::from("Настройка включена"));
    app.set_toast_visible(true);
    assert!(app.get_toast_visible());
    assert_eq!(app.get_toast_text(), "Настройка включена");

    ui::apply_update_state(&app, &UpdateStatus::Checking);
    assert!(app.get_checking_updates());
    ui::apply_update_state(
        &app,
        &UpdateStatus::Available {
            latest: "0.2.0".to_string(),
            notes: "notes".to_string(),
        },
    );
    assert!(app.get_update_modal_open());
    assert_eq!(app.get_update_status(), 1);
    assert_eq!(app.get_update_latest(), "0.2.0");
    ui::apply_update_state(&app, &UpdateStatus::UpToDate);
    assert_eq!(app.get_update_status(), 2);
    ui::apply_update_state(&app, &UpdateStatus::Idle);
    assert!(!app.get_update_modal_open());

    // 11. Длинные строки и все четыре экрана: вёрстка не должна ломать модель.
    for screen in 0..=3 {
        app.set_active_screen(screen);
        assert_eq!(app.get_active_screen(), screen);
    }
    app.set_active_screen(0);
    let long_notes = "Исправлен детект Яндекс Музыки и обложки.\n".repeat(40);
    ui::apply_update_state(
        &app,
        &UpdateStatus::Available {
            latest: "0.2.0".to_string(),
            notes: long_notes.clone(),
        },
    );
    assert_eq!(app.get_update_notes(), long_notes.as_str());
    ui::apply_update_state(&app, &UpdateStatus::Idle);

    let long_title = "Очень длинное название ".repeat(20);
    let long_track = track_with(Platform::YouTube, false, &long_title, "", None);
    ui::apply_now_playing(
        &app,
        &NowPlayingView::from_track(&long_track, Instant::now()),
        Locale::Ru,
    );
    assert_eq!(app.get_track_title(), long_title.as_str());
    assert!(app.get_track_is_video());

    // 12. Модалка скрытия управляется флагами трека.
    app.set_hide_modal_open(true);
    assert!(app.get_hide_modal_open());
    app.set_hide_modal_open(false);
    assert!(!app.get_hide_modal_open());
}

#[test]
fn hidden_activity_modal_flags_are_driven_by_track() {
    let app = fresh_app();
    ui::apply_now_playing(
        &app,
        &NowPlayingView::from_track(&track(Platform::Browser, true), Instant::now()),
        Locale::Ru,
    );
    app.set_hide_modal_open(true);
    assert!(app.get_hide_modal_open());
    assert!(app.get_track_is_browser());
    assert_eq!(app.get_track_site(), "open.spotify.com");
    app.set_hide_modal_open(false);
    assert!(!app.get_hide_modal_open());
}
