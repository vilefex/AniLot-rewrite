# Anixart API: таблица маршрутов

## Таблица маршрутов

`crates/anilot-core/src/anixart/routes.rs` содержит 285 пар «HTTP method + path template»: 166 GET и 119 POST. Любой путь из таблицы может быть вызван через `AnixartClient::call`; typed client methods и подробные модели существуют не для всех 285 записей.

`crates/anilot-core/tests/routes_parity.rs` сверяет таблицу с `tests/routes_parity.txt`, проверяет количество/методы/пути и отправляет запросы на локальный mock server с тестовым токеном и JSON body. Это проверка согласованности локального клиента, а не live health check Anixart и не подтверждение, что upstream продолжает поддерживать каждый endpoint.

## Проверка

```
cargo test -p anilot-core --test routes_parity   # parity table + requests to local mock server
```
