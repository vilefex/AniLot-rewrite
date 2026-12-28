# Anixart API: таблица маршрутов

[← Оглавление](README.md) · [README проекта](../README.ru.md)

## Таблица маршрутов

`crates/anilot-core/src/anixart/routes.rs` содержит 285 пар «HTTP method + path template»: 166 GET и 119 POST. Любой путь из таблицы может быть вызван через `AnixartClient::call`; typed client methods и подробные модели существуют не для всех 285 записей.

`crates/anilot-core/tests/routes_parity.rs` сверяет таблицу с `tests/routes_parity.txt`, проверяет количество/методы/пути и отправляет запросы на локальный mock server с тестовым токеном и JSON body. Это проверка согласованности локального клиента, а не live health check Anixart и не подтверждение, что upstream продолжает поддерживать каждый endpoint.

## Подпись запросов

`anixart/sign.rs` добавляет заголовки мобильного клиента Anixart 11: `User-Agent` с версией, одноразовую подпись `Sign`, пустой `X-Media-Session`, `X-Codec-Profile` и необязательный `API-Version`. Если сервер перестал принимать клиента, версию можно переопределить переменными [`ANILOT_ANIXART_*`](CONFIGURATION.md#подпись-и-версия-anixart).

## Проверка

```
cargo test -p anilot-core --test routes_parity   # parity table + requests to local mock server
```
