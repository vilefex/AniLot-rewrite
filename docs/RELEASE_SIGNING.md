# Подпись релизных сборок

[← Оглавление](README.md)

## Android

CI собирает **подписанный release APK** отдельно для каждого ABI:

| Файл | ABI | Для чего |
| --- | --- | --- |
| `anilot-android-arm64-v8a.apk` | ARM 64-bit | почти все современные телефоны и планшеты |
| `anilot-android-armeabi-v7a.apk` | ARM 32-bit | старые устройства |
| `anilot-android-x86_64.apk` | x86 64-bit | эмуляторы, Chromebook, устройства на Intel/AMD |
| `anilot-android-x86.apk` | x86 32-bit | старые эмуляторы |

`versionCode` = `10 + N`, где `N` зависит от ABI (`armeabi-v7a`=1, `arm64-v8a`=2, `x86`=3, `x86_64`=4), поэтому APK разных ABI не конфликтуют, а обновление остаётся «новее» предыдущего.

### Секреты репозитория

Один раз создайте ключ (храните его и пароли в надёжном месте — потеря ключа означает, что обновить приложение поверх нельзя):

```bash
keytool -genkeypair -v -keystore anilot-release.jks -storetype PKCS12 \
  -alias anilot -keyalg RSA -keysize 4096 -validity 10000
base64 -w0 anilot-release.jks > anilot-release.jks.b64   # macOS: base64 -i anilot-release.jks
```

*Settings → Secrets and variables → Actions → New repository secret*:

| Секрет | Значение |
| --- | --- |
| `ANDROID_KEYSTORE_BASE64` | содержимое `anilot-release.jks.b64` |
| `ANDROID_KEYSTORE_PASSWORD` | пароль хранилища |
| `ANDROID_KEY_ALIAS` | `anilot` (псевдоним ключа) |
| `ANDROID_KEY_PASSWORD` | пароль ключа (если пусто — используется пароль хранилища) |

Что делает CI:

* секреты заданы — APK подписывается вашим ключом;
* секретов нет (pull request из fork, ключ ещё не настроен) — создаётся **временный** ключ, и APK годится только для проверки;
* релизный тег `v*` без секретов — задание Android завершается ошибкой, чтобы не опубликовать APK с одноразовой подписью.

Проверить подпись скачанного APK: `apksigner verify --verbose --print-certs anilot-android-arm64-v8a.apk`.

Локально те же переменные называются `ANILOT_KEYSTORE` (путь к файлу), `ANILOT_KEYSTORE_PASSWORD`, `ANILOT_KEY_ALIAS`, `ANILOT_KEY_PASSWORD`; без них `scripts/build-android-compose.sh` подписывает APK отладочным ключом Android.

## macOS

`.dmg` содержит `AniLot.app`, подписанный ad-hoc (`codesign -s -`). Для Apple Silicon подпись обязательна, ad-hoc её удовлетворяет, но Gatekeeper всё равно спросит подтверждение: *ПКМ по AniLot.app → Открыть* (или `xattr -dr com.apple.quarantine /Applications/AniLot.app`). Подпись Developer ID и нотаризация требуют платной учётной записи Apple Developer и в CI не настроены.

## Выпуск релиза

Тег вида `vMAJOR.MINOR.PATCH[-suffix]` запускает публикацию. Она происходит, только если успешны все задания и есть все артефакты:

`anilot-windows-x86_64.zip`, `anilot-linux-x86_64.tar.gz`, `anilot-macos-apple-silicon.dmg`, `anilot-macos-intel.dmg`, четыре `anilot-android-<abi>.apk` и `AniLot.ipa`.
