# Документация AniLot

Документы сверены с исходным деревом <code>main</code> на source snapshot <code>b436745012de80a53f48620343f60f9db8210ec5</code> от 7 декабря 2026 года. Индекс показывает, какой документ является основным источником сведений по подсистеме.

| Документ | Содержание |
| --- | --- |
| [ARCHITECTURE.md](ARCHITECTURE.md) | Реальные каталоги, Rust core, desktop UI, FFI и CI |
| [PLAYER_ARCHITECTURE.md](PLAYER_ARCHITECTURE.md) | PlayerController, события, desktop rendering, mobile player и доказательства тестирования |
| [ZERO_COPY.md](ZERO_COPY.md) | Native desktop video planes, GPU synchronization, GPU selection и fallback |
| [HARDWARE_TEST_PLAN.md](HARDWARE_TEST_PLAN.md) | Пошаговые проверки native video на реальном оборудовании |
| [NATIVE_MOBILE.md](NATIVE_MOBILE.md) | Android Compose, iOS SwiftUI, UniFFI/JNI/C и surface lifecycle |
| [SOURCES.md](SOURCES.md) | Anixart sources, external catalogs, provider handlers, HLS и subtitles |
| [ANIXART_ROUTES.md](ANIXART_ROUTES.md) | Таблица маршрутов Anixart и parity test |
| [RELEASE_PAGE.md](RELEASE_PAGE.md) | Структура и поведение экрана релиза |
| [THIRD_PARTY.md](THIRD_PARTY.md) | Pinned media dependencies, packaging и license obligations |

Пользовательские README находятся в корне: <code>README.md</code> (English) и <code>README.ru.md</code> (Русский). Точные build entry points и pinned versions находятся в <code>scripts/</code> и <code>.github/workflows/ci.yml</code>; при изменении команды, версии или артефакта обновляйте документацию вместе с кодом.

Автоматические тесты и CI не заменяют ручное тестирование на устройствах. Не отмечайте hardware checklist как пройденный без проверки конкретной ОС, устройства, GPU и драйвера.
