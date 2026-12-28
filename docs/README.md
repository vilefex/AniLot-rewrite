# 📚 Документация AniLot

[← На главную](../README.ru.md)

## С чего начать

| Я хочу… | Читать |
| --- | --- |
| Установить или собрать приложение | [README](../README.ru.md) |
| Настроить переменные или разобраться с проблемой | [CONFIGURATION.md](CONFIGURATION.md) |
| Понять устройство проекта | [ARCHITECTURE.md](ARCHITECTURE.md) |
| Внести изменения | [CONTRIBUTING.md](../CONTRIBUTING.md) |

## Все документы

### 🧩 Устройство
| Документ | Содержание |
| --- | --- |
| [ARCHITECTURE.md](ARCHITECTURE.md) | Каталоги, Rust core, desktop UI, FFI, CI |
| [NATIVE_MOBILE.md](NATIVE_MOBILE.md) | Android, iOS, UniFFI и жизненный цикл surface |
| [RELEASE_PAGE.md](RELEASE_PAGE.md) | Поведение экрана релиза |

### ▶️ Видео
| Документ | Содержание |
| --- | --- |
| [PLAYER_ARCHITECTURE.md](PLAYER_ARCHITECTURE.md) | PlayerController, события, вывод видео |
| [ZERO_COPY.md](ZERO_COPY.md) | Нативные видеоплоскости и синхронизация GPU |
| [HARDWARE_TEST_PLAN.md](HARDWARE_TEST_PLAN.md) | Ручные проверки на устройствах |

### 📦 Данные и источники
| Документ | Содержание |
| --- | --- |
| [SOURCES.md](SOURCES.md) | Провайдеры, внешние каталоги, HLS, субтитры |
| [TORRENTS.md](TORRENTS.md) | Трекеры и TorrServer |
| [ANIXART_ROUTES.md](ANIXART_ROUTES.md) | Маршруты и подпись запросов Anixart |

### 🚀 Выпуск
| Документ | Содержание |
| --- | --- |
| [RELEASE_SIGNING.md](RELEASE_SIGNING.md) | Подпись APK и macOS |
| [THIRD_PARTY.md](THIRD_PARTY.md) | Зависимости и лицензии |
| [SECURITY.md](../SECURITY.md) | Данные, сеть, известные риски |
| [CHANGELOG.md](../CHANGELOG.md) | История изменений |

---

> [!NOTE]
> Документация обновлена по дереву `main`, коммит `f0add20`, путём чтения исходного кода: приложение при этом не собиралось и не запускалось. Точные команды и версии находятся в `scripts/` и `.github/workflows/ci.yml` — при их изменении обновляйте документы вместе с кодом.
