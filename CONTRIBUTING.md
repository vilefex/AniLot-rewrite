# 🤝 Участие в проекте

## Перед pull request

```bash
cargo test -p anilot-core
cargo test -p anilot-player --features testing
cargo test --manifest-path platform/ffi/Cargo.toml
cargo build --release -p anilot-app
```

Для настоящей libmpv:

```bash
ANILOT_LIBMPV_TEST=1 cargo test -p anilot-player --test libmpv_smoke -- --ignored --nocapture --test-threads=1
```

Ignored-тесты `live` обращаются к реальным сторонним сайтам — запускайте их намеренно.

## Правила

- Общая логика живёт в `anilot-core` / `anilot-player`, а не дублируется в интерфейсах.
- Новый API для мобильных клиентов: Rust → экспорт UniFFI → обёртка Kotlin/Swift → экран. Проверяйте все три клиента.
- Не блокируйте UI-поток сетью и файлами.
- Маршруты Anixart: правьте `tests/routes_parity.txt` и пересоздавайте `routes.rs`, а не наоборот.
- Версии медиабиблиотек меняются только вместе с [THIRD_PARTY.md](docs/THIRD_PARTY.md).
- Не переносите код и ресурсы из проектов с несовместимой лицензией.
- Изменили поведение, команду или артефакт — обновите документацию в том же PR.

## Сообщения об ошибках

Укажите платформу и версию ОС, GPU и драйвер (для проблем с видео), источник и качество, шаги воспроизведения и очищенный от секретов журнал.
