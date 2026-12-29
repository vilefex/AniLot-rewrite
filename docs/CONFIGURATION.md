# ⚙ Конфигурация и диагностика

[← Оглавление](README.md) · [README](../README.ru.md)

## Переменные окружения приложения

### Каталог, сеть и данные

| Переменная | Назначение |
| --- | --- |
| `ANILOT_DATA_DIR` | Другой каталог данных приложения |
| `ANILOT_IMAGE_PROXY` | Свой шаблон прокси обложек; `{url}` — закодированный исходный адрес |
| `ANILOT_SHIKIMORI_BASE` | Зеркало Shikimori, которое пробуется раньше встроенных |
| `ANILOT_EXTERNAL_SOURCES=0` | Не подмешивать AnimeLib, AnimeVost, SameBand и YummyAnime |
| `ANILOT_KODIK_HIDDEN=0` | Не проверять скрытые 720p/1080p у Kodik |

### Торренты

| Переменная | Назначение |
| --- | --- |
| `ANILOT_TORRENTS=0` | Полностью отключить торренты |
| `ANILOT_TORRSERVER_URL` | Адрес TorrServer (по умолчанию `http://127.0.0.1:8090`) |
| `ANILOT_TORRSERVER_STRICT=1` | Задумана для строгой проверки суммы. **Сейчас не действует**: проверка не подключена к установке ([подробнее](TORRENTS.md#проверка-загруженного-файла)) |
| `ANILOT_PROWLARR_URL`, `ANILOT_PROWLARR_KEY` | Адрес и ключ API Prowlarr |

### Подпись и версия Anixart

Значения переопределяются без пересборки, если сервер перестал принимать клиента (`anixart/sign.rs`).

| Переменная | Назначение |
| --- | --- |
| `ANILOT_ANIXART_VERSION_NAME` | Имя версии в `User-Agent` |
| `ANILOT_ANIXART_VERSION_CODE` | Код сборки; входит в `Sign` и `User-Agent` |
| `ANILOT_ANIXART_BETA` | `1` / `0`: параметр `is_beta` для `/config/toggles` |
| `ANILOT_ANIXART_API_VERSION` | Значение `API-Version`; пусто или `off` — не отправлять |

### Видео

| Переменная | Назначение |
| --- | --- |
| `ANILOT_LIBMPV_DIR` | Дополнительный каталог поиска libmpv |
| `ANILOT_SOFTWARE_VIDEO=1` | Отключить нативные видеоплоскости (вывод через память) |
| `ANILOT_X11_UNDERLAY` | `managed` или `override`, см. [ZERO_COPY.md](ZERO_COPY.md) |
| `ANILOT_GPU` | Выбор GPU: `nvidia` / `amd` / `intel`, render-узел или PCI-адрес |

## Переменные сборки

| Переменная | Назначение |
| --- | --- |
| `ANILOT_UPDATE_REPO` | `owner/name` репозитория для проверки обновлений; без неё раздел обновлений скрыт |
| `ANILOT_VERSION_NAME` | `versionName` Android-сборки |
| `ANDROID_ABI` | `arm64-v8a` (по умолчанию), `armeabi-v7a`, `x86_64`, `x86` |
| `ANDROID_BUILD` | `release` (по умолчанию) или `debug` |
| `SKIP_MPV_BUILD=1` | Использовать уже собранную libmpv |
| `WITH_SIM=1` | Добавить iOS-сборку для симулятора |
| `ANILOT_KEYSTORE*`, `ANILOT_KEY_*` | Подпись APK, см. [RELEASE_SIGNING.md](RELEASE_SIGNING.md) |

```bash
ANILOT_UPDATE_REPO=vilefex/AniLot-rewrite cargo build --release -p anilot-app
```

## Данные приложения

| Файл / каталог | Содержимое |
| --- | --- |
| `store.json` | Настройки, аккаунты, позиции, загрузки, кэш метаданных |
| `secret.key` | Ключ шифрования сохранённых паролей |
| `torrserver/` | Скачанный TorrServer и его база |

Расположение каталога указано в [README](../README.ru.md#переменные-окружения-и-данные).

## Диагностика

| Симптом | Что проверить |
| --- | --- |
| Не найдена libmpv | Установлен ли пакет / лежит ли DLL рядом; `ANILOT_LIBMPV_DIR` |
| Чёрный экран или видео перекрывает кнопки | `ANILOT_SOFTWARE_VIDEO=1`; на X11 — `ANILOT_X11_UNDERLAY=managed` |
| Не работает вход / ошибки API | Резервный адрес API в настройках; переменные `ANILOT_ANIXART_*` |
| Нет обложек | Прокси обложек в «Сеть и кэш» |
| Торрент не играет | «Настройки → Торренты → Проверить TorrServer»; есть ли раздающие |

> [!CAUTION]
> Прежде чем прикладывать журнал к issue, удалите из него токены, cookies, ключи API и ссылки с параметрами доступа.
