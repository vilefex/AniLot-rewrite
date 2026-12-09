import SwiftUI

/// Хаб настроек: те же группы и пункты, что в «Настройках» desktop-версии.
struct SettingsView: View {
    @EnvironmentObject var app: AppState
    @Environment(\.pal) private var pal
    @State private var version = ""
    @State private var accounts = 0
    @State private var shiki = ShikiState()

    var body: some View {
        let s = app.settings
        ScrollView {
            VStack(alignment: .leading, spacing: 8) {
                HStack(spacing: 12) {
                    VStack(alignment: .leading, spacing: 2) {
                        Text(app.authorized ? (app.session.login.isEmpty ? "Аккаунт Anixart" : app.session.login) : "Вы не вошли").font(.body.weight(.bold))
                        Text(app.authorized ? "Аккаунт Anixart" : "Нужен для закладок, истории и синхронизации").font(.caption).foregroundStyle(pal.muted)
                    }
                    Spacer()
                    if app.authorized {
                        Button("Выйти") { Task { try? await Api.signOut(); app.session = SessionInfo() } }.buttonStyle(AniButtonStyle(primary: false))
                    } else {
                        NavigationLink("Войти") { LoginView().aniScreen() }.buttonStyle(AniButtonStyle())
                    }
                }
                .padding(14).aniCard()

                // Семь разделов одним списком: всё, что относится к одной теме, лежит внутри раздела.
                NavRow(icon: "person", title: "Аккаунт", subtitle: accounts == 0 ? "Вход и запомненные пароли" : "Запомнено аккаунтов: \(accounts)") { AccountSettings() }
                NavRow(icon: "paintpalette", title: "Внешний вид", subtitle: "\(s.theme == "Light" ? "Светлая" : "Тёмная") тема · акцент #\(String(format: "%06X", Int(s.accent) & 0xFFFFFF))") { AppearanceSettings() }
                NavRow(icon: "film", title: "Воспроизведение", subtitle: "\(playerLabel(s.player)) · качество \(qualityLabel(s.preferredQuality))") { PlaybackSettings() }
                NavRow(icon: "arrow.down.circle", title: "Загрузки", subtitle: "Качество: \(qualityLabel(s.downloadQuality)) · \(s.openDownloadsInSystemPlayer ? "«Открыть в…»" : "плеер из настроек")") { DownloadSettings() }
                NavRow(icon: "network", title: "Сеть и кэш", subtitle: "Резервный адрес API, прокси, кэш обложек") { NetworkSettings() }
                NavRow(icon: "cloud", title: "Shikimori", subtitle: shiki.nickname.map { "Подключён: \($0)" } ?? "Синхронизация списков") { ShikimoriSettings() }
                NavRow(icon: "info.circle", title: "О приложении", subtitle: "AniLot \(version) · обновления") { AboutSettings() }
            }
            .padding(16)
        }
        .aniScreen()
        .navigationTitle("Настройки")
        .task {
            version = await Api.version()
            accounts = (try? await Api.savedAccounts().count) ?? 0
            shiki = (try? await Api.shikiState()) ?? ShikiState()
        }
    }
}

let playerOptions: [(String, String)] = [
    ("Builtin", "Встроенный (libmpv)"),
    ("System", "Системный выбор"), ("Vlc", "VLC"), ("Outplayer", "Outplayer"), ("NPlayer", "nPlayer"), ("CopyLink", "Скопировать ссылку"),
]

func playerLabel(_ id: String) -> String { playerOptions.first { $0.0 == id }?.1 ?? id }

/// Каркас страницы настроек: фон, заголовок, отступы.
private struct SettingsPage<Content: View>: View {
    let title: String
    @ViewBuilder let content: () -> Content

    var body: some View {
        ScrollView {
            VStack(alignment: .leading, spacing: 8) { content() }
                .frame(maxWidth: .infinity, alignment: .leading)
                .padding(16)
        }
        .aniScreen()
        .navigationTitle(title)
        .navigationBarTitleDisplayMode(.inline)
    }
}

private struct ToggleRow: View {
    @EnvironmentObject var app: AppState
    let title: String
    let value: Bool
    let key: String

    var body: some View {
        Toggle(title, isOn: Binding(get: { value }, set: { v in Task { await app.set(key, v ? "true" : "false") } }))
            .tint(app.pal.accent)
    }
}

private func jsonString(_ v: String) -> String {
    (try? String(data: JSONEncoder().encode(v), encoding: .utf8)) ?? "\"\""
}

// ───────── Аккаунт ─────────

private struct AccountSettings: View {
    @EnvironmentObject var app: AppState
    @Environment(\.pal) private var pal
    @State private var saved: [String] = []

    var body: some View {
        SettingsPage(title: "Аккаунт") {
            HStack(spacing: 12) {
                VStack(alignment: .leading, spacing: 2) {
                    if app.authorized {
                        Text(app.session.login).font(.body.weight(.bold))
                        Text("Вы вошли в Anixart").font(.footnote).foregroundStyle(pal.success)
                    } else {
                        Text("Вы не вошли").font(.body.weight(.bold))
                        Text("Закладки, история и оценки доступны после входа").font(.caption).foregroundStyle(pal.muted)
                    }
                }
                Spacer()
                if app.authorized {
                    Button("Выйти") { Task { try? await Api.signOut(); app.session = SessionInfo() } }.buttonStyle(AniButtonStyle(primary: false))
                } else {
                    NavigationLink("Войти") { LoginView().aniScreen() }.buttonStyle(AniButtonStyle())
                }
            }
            .padding(14).aniCard()

            GroupTitle("Запомненный вход")
            ToggleRow(title: "Запоминать пароль на этом устройстве", value: app.settings.rememberPassword, key: "remember_password")
            NoteText("После выхода можно войти снова одним нажатием: выберите аккаунт на экране входа. Пароль хранится на устройстве в обфусцированном виде — это не шифрование.")

            if !saved.isEmpty {
                GroupTitle("Сохранённые аккаунты")
                ForEach(saved, id: \.self) { name in
                    HStack(spacing: 8) {
                        Text(name)
                        Spacer()
                        Chip(title: "Войти", selected: true) { Task { if let s = try? await Api.signInSaved(name) { app.session = s } } }
                        Chip(title: "Забыть") { Task { try? await Api.forgetAccount(name); saved = (try? await Api.savedAccounts()) ?? [] } }
                    }
                }
            }
        }
        .task { saved = (try? await Api.savedAccounts()) ?? [] }
    }
}

// ───────── Внешний вид ─────────

private struct AppearanceSettings: View {
    @EnvironmentObject var app: AppState
    @State private var hex = ""
    @State private var custom = Color(hex: 0xFF8A1F)
    private let accents: [UInt32] = [0xFF8A1F, 0xE53935, 0xEC407A, 0x8E24AA, 0x3F51B5, 0x039BE5, 0x00ACC1, 0x43A047, 0xFFC107]

    var body: some View {
        SettingsPage(title: "Внешний вид") {
            GroupTitle("Тема")
            HStack(spacing: 8) {
                Chip(title: "Тёмная", selected: app.settings.theme != "Light") { Task { await app.set("theme", "\"Dark\"") } }
                Chip(title: "Светлая", selected: app.settings.theme == "Light") { Task { await app.set("theme", "\"Light\"") } }
            }
            GroupTitle("Цвет акцента")
            ScrollView(.horizontal, showsIndicators: false) {
                HStack(spacing: 12) {
                    ForEach(accents, id: \.self) { c in
                        Circle().fill(Color(hex: c)).frame(width: 36, height: 36)
                            .overlay(Circle().stroke(app.pal.text, lineWidth: Int64(c) == app.settings.accent ? 3 : 0))
                            .onTapGesture { choose(c) }
                    }
                }.padding(.vertical, 4)
            }
            // Системный выбор цвета: палитра, спектр и ползунки — доступен абсолютно любой цвет.
            ColorPicker("Свой цвет — палитра, спектр, ползунки", selection: $custom, supportsOpacity: false)
                .padding(14).aniCard()
            TextField("HEX, RRGGBB", text: $hex)
                .textFieldStyle(.roundedBorder).textInputAutocapitalization(.characters).autocorrectionDisabled()
                .onChange(of: hex) { v in
                    let clean = String(v.filter { $0.isHexDigit }.prefix(6)).uppercased()
                    if clean != v { hex = clean }
                    if clean.count == 6, let n = UInt32(clean, radix: 16), n != custom.rgbHex { custom = Color(hex: n) }
                }
            Button("Вернуть оранжевый") { choose(0xFF8A1F) }.buttonStyle(AniButtonStyle(primary: false))
            NoteText("Основной стиль AniLot — чёрный и оранжевый; акцентом может быть абсолютно любой цвет.")
        }
        .onAppear {
            custom = Color(hex: UInt32(app.settings.accent & 0xFFFFFF))
            hex = String(format: "%06X", custom.rgbHex)
        }
        // Выбор цвета в системной палитре меняется непрерывно — сохраняем с небольшой задержкой.
        .task(id: custom.rgbHex) {
            let value = custom.rgbHex
            hex = String(format: "%06X", value)
            guard Int64(value) != app.settings.accent & 0xFFFFFF else { return }
            try? await Task.sleep(nanoseconds: 150_000_000)
            if Task.isCancelled { return }
            await app.set("accent", String(value))
        }
    }

    private func choose(_ c: UInt32) { custom = Color(hex: c) }
}

// ───────── Плеер, воспроизведение ─────────

/// Плеер и качество просмотра — часть раздела «Воспроизведение».
private struct PlayerSettings: View {
    @EnvironmentObject var app: AppState
    private let qualities = qualityOptions
    private let speeds: [Double] = [0.75, 1.0, 1.25, 1.5, 2.0]

    var body: some View {
        Group {
            GroupTitle("Плеер")
            ForEach(playerOptions, id: \.0) { id, label in
                Button {
                    Task { await app.set("player", jsonString(id)) }
                } label: {
                    HStack {
                        Image(systemName: app.settings.player == id ? "largecircle.fill.circle" : "circle").foregroundStyle(app.pal.accent)
                        Text(label).foregroundStyle(app.pal.text)
                        Spacer()
                    }.padding(.vertical, 6)
                }.buttonStyle(.plain)
            }
            NoteText("В приложении нет встроенного декодера: серия открывается в VLC, Outplayer, nPlayer или системном плеере.")

            GroupTitle("Качество просмотра")
            ScrollView(.horizontal, showsIndicators: false) {
                HStack(spacing: 8) {
                    ForEach(qualities, id: \.self) { q in
                        Chip(title: qualityLabel(q), selected: app.settings.preferredQuality == q) {
                            Task { await app.set("preferred_quality", jsonString(q)) }
                        }
                    }
                }
            }
            NoteText("Максимум — 2160p (4K). Если у серии нет выбранного качества, берётся ближайшее меньшее; «Авто» — лучшее из доступных.")
            GroupTitle("Скорость воспроизведения")
            ScrollView(.horizontal, showsIndicators: false) {
                HStack(spacing: 8) {
                    ForEach(speeds, id: \.self) { v in
                        Chip(title: "\(v)×", selected: app.settings.playbackSpeed == v) { Task { await app.set("playback_speed", String(v)) } }
                    }
                }
            }
        }
    }
}

/// Серии, AniSkip и учёт прогресса — часть раздела «Воспроизведение».
private struct BehaviorSettings: View {
    @EnvironmentObject var app: AppState

    var body: some View {
        let s = app.settings
        Group {
            GroupTitle("Серии и AniSkip")
            ToggleRow(title: "Запоминать озвучку и источник", value: s.rememberSource, key: "remember_source")
            ToggleRow(title: "Искать метки опенингов и эндингов (AniSkip)", value: s.aniskip, key: "aniskip")
            if s.aniskip { ToggleRow(title: "Показывать пропуск опенинга", value: s.autoSkip, key: "auto_skip") }
            GroupTitle("Прогресс просмотра")
            ToggleRow(title: "Автоматически запускать следующую серию", value: s.autoNext, key: "auto_next")
            ToggleRow(title: "Запоминать позицию просмотра", value: s.savePosition, key: "save_position")
            ToggleRow(title: "Отмечать серию просмотренной при запуске", value: s.markWatched, key: "mark_watched")
            NoteText("Метки AniSkip показываются при выборе качества. Автопропуск и позиция просмотра работают только в mpv на desktop: внешние iOS-плееры не сообщают приложению, что происходит в плеере. Отметка о просмотре ставится при запуске серии.")
        }
    }
}

private struct PlaybackSettings: View {
    var body: some View {
        SettingsPage(title: "Воспроизведение") {
            PlayerSettings()
            BehaviorSettings()
        }
    }
}

// ───────── Загрузки ─────────

private struct DownloadSettings: View {
    @EnvironmentObject var app: AppState
    @State private var size: Int64 = 0

    var body: some View {
        let s = app.settings
        SettingsPage(title: "Загрузки") {
            GroupTitle("Качество загрузки")
            ScrollView(.horizontal, showsIndicators: false) {
                HStack(spacing: 8) {
                    ForEach(["ask"] + qualityOptions, id: \.self) { q in
                        Chip(title: qualityLabel(q), selected: s.downloadQuality == q) {
                            Task { await app.set("download_quality", jsonString(q)) }
                        }
                    }
                }
            }
            NoteText("«Спрашивать» — при каждой загрузке показывается список качеств, доступных у этой серии. Если выбранного качества нет, скачивается ближайшее меньшее; «Авто» — лучшее из доступных.")

            GroupTitle("Скачанные серии")
            ToggleRow(title: "Открывать через «Открыть в…»", value: s.openDownloadsInSystemPlayer, key: "open_downloads_in_system_player")
            NoteText("В iOS нет единого плеера по умолчанию: скачанный файл передаётся системному меню «Открыть в…» со всеми установленными видеоплеерами (VLC, Infuse, nPlayer, Outplayer…). Выключите, чтобы использовать плеер из раздела «Воспроизведение».")
            HStack { Text("Скачанные серии").foregroundStyle(app.pal.muted); Spacer(); Text(formatSize(size)).fontWeight(.semibold) }
                .padding(14).aniCard()
        }
        .task { size = await Api.downloadsSize() }
    }
}

// ───────── Сеть, данные ─────────

private struct NetworkSettings: View {
    @EnvironmentObject var app: AppState
    @State private var proxy = ""

    var body: some View {
        SettingsPage(title: "Сеть и кэш") {
            GroupTitle("Подключение к Anixart")
            ToggleRow(title: "Альтернативное подключение", value: app.settings.alternativeConnection, key: "alternative_connection")
            NoteText("Использует резервный адрес API. Включите, если приложение не может загрузить ленту или войти.")
            GroupTitle("Обложки")
            ToggleRow(title: "Прокси, если CDN обложек недоступен", value: app.settings.imageProxyEnabled, key: "image_proxy_enabled")
            TextField("Свой прокси (https://proxy/?url={url})", text: $proxy)
                .textFieldStyle(.roundedBorder).textInputAutocapitalization(.never).autocorrectionDisabled()
                .onChange(of: proxy) { v in Task { await app.set("image_proxy", jsonString(v.trimmingCharacters(in: .whitespaces))) } }
            NoteText("Обложки загружаются параллельно и сохраняются на устройстве в уменьшенном виде.")
            DataSettings()
        }
        .onAppear { proxy = app.settings.imageProxy }
    }
}

private struct DataSettings: View {
    @EnvironmentObject var app: AppState
    @Environment(\.pal) private var pal
    @State private var cache: Int64 = 0
    @State private var downloads: Int64 = 0
    @State private var message: String?

    var body: some View {
        Group {
            GroupTitle("Кэш и данные")
            VStack(spacing: 8) {
                stat("Кэш обложек", formatSize(cache))
                stat("Скачанные серии", formatSize(downloads))
                stat("Лимит кэша обложек", formatSize(app.settings.maxCacheBytes))
            }
            .padding(14).aniCard()

            GroupTitle("Очистка")
            Button("Очистить кэш обложек") {
                Task {
                    let n = await Api.clearImageCache()
                    message = "Освобождено \(formatSize(Int64(n)))"
                    await reload()
                }
            }.buttonStyle(AniButtonStyle(primary: false))
            Button("Очистить историю поиска") {
                Task { try? await Api.clearSearchHistory(); message = "История поиска очищена" }
            }.buttonStyle(AniButtonStyle(primary: false))
            NoteText("Скачанные серии удаляются на вкладке «Загрузки».")
            if let message { Text(message).font(.footnote).foregroundStyle(pal.success) }
        }
        .task { await reload() }
    }

    private func stat(_ label: String, _ value: String) -> some View {
        HStack { Text(label).foregroundStyle(pal.muted); Spacer(); Text(value).fontWeight(.semibold) }
    }

    private func reload() async {
        cache = await Api.imageCacheSize()
        downloads = await Api.downloadsSize()
    }
}

// ───────── Обновления, о приложении ─────────

private struct UpdateSettings: View {
    @Environment(\.pal) private var pal
    @State private var info: UpdateInfo?
    @State private var busy = false
    @State private var error: String?

    var body: some View {
        Group {
            GroupTitle("Обновления")
            Text("Установлена версия \(info?.current ?? "")").foregroundStyle(pal.muted)
            if let error {
                Text(error).foregroundStyle(pal.danger)
            } else if let i = info {
                if !i.configured {
                    Text("Проверка обновлений не настроена в этой сборке (ANILOT_UPDATE_REPO).").font(.footnote).foregroundStyle(pal.muted)
                } else if i.isNewer == true {
                    Text("Доступна новая версия: \(i.name ?? i.tag ?? "")").font(.body.weight(.bold))
                    if let notes = i.notes, !notes.isEmpty { Text(notes).font(.footnote).foregroundStyle(pal.muted).lineLimit(12) }
                    if let p = i.pageUrl { Button("Страница релиза") { Players.openURL(p) }.buttonStyle(AniButtonStyle(primary: false)) }
                    if let a = i.assetUrl { Button("Скачать \(i.assetName ?? "")") { Players.openURL(a) }.buttonStyle(AniButtonStyle()) }
                } else {
                    Text("Установлена последняя версия").foregroundStyle(pal.success)
                }
            }
            Button(busy ? "Проверяем…" : "Проверить обновления") { Task { await check() } }
                .buttonStyle(AniButtonStyle(primary: false)).disabled(busy)
            NoteText("Приложение только сообщает о новой версии и даёт ссылку — установка выполняется вручную.")
        }
        .task { await check() }
    }

    private func check() async {
        busy = true; error = nil
        do { info = try await Api.checkUpdate() } catch { self.error = humanMessage(error) }
        busy = false
    }
}

private struct AboutSettings: View {
    @Environment(\.pal) private var pal
    @State private var version = ""

    var body: some View {
        SettingsPage(title: "О приложении") {
            Text("AniLot").font(.largeTitle.bold()).foregroundStyle(pal.accent)
            Text("Версия \(version)").foregroundStyle(pal.muted)
            Text("Неофициальный клиент Anixart. Не связан с командами Anixart и Shikimori.").font(.subheadline)
            Text("Ядро на Rust (anilot-core) общее для desktop, Android и iOS. Видео открывается во внешних плеерах.").font(.footnote).foregroundStyle(pal.muted)
            Button("Исходный код") { Players.openURL("https://github.com/vilefex/AniLot-rewrite") }.buttonStyle(AniButtonStyle(primary: false))
            Button("Сообщить о проблеме") { Players.openURL("https://github.com/vilefex/AniLot-rewrite/issues") }.buttonStyle(AniButtonStyle(primary: false))
            NoteText("Иконки интерфейса — Lucide (ISC). Лицензия проекта — MIT.")
            UpdateSettings()
        }
        .task { version = await Api.version() }
    }
}

// ───────── Shikimori ─────────

private struct ShikimoriSettings: View {
    @EnvironmentObject var app: AppState
    @Environment(\.pal) private var pal
    @State private var state = ShikiState()
    @State private var status = SyncStatus()
    @State private var clientId = ""
    @State private var clientSecret = ""
    @State private var code = ""
    @State private var nickname = ""
    @State private var busy = false
    @State private var message: String?
    @State private var copied: String?

    /// Оба Redirect URI приходят из ядра; запасные значения — те же самые.
    private var redirectUris: [String] { state.redirectUris.isEmpty ? ["http://127.0.0.1:53682/callback", "anilot://shikimori"] : state.redirectUris }
    private var redirectBlock: String { state.redirectBlock.isEmpty ? redirectUris.joined(separator: "\n") : state.redirectBlock }

    private func copy(_ text: String, _ done: String) {
        UIPasteboard.general.string = text
        copied = done
        Task { try? await Task.sleep(nanoseconds: 2_000_000_000); if copied == done { copied = nil } }
    }

    var body: some View {
        SettingsPage(title: "Shikimori") {
            GroupTitle("Приложение Shikimori (OAuth)")
            NoteText("1. Откройте shikimori.io/oauth/applications и создайте приложение с названием «AniLot».\n2. В поле Redirect URI вставьте оба адреса ниже (каждый на своей строке): один и тот же Client ID будет работать и на iPhone, и на ПК. Кнопка «Копировать оба адреса» копирует ровно то, что нужно.\n3. Скопируйте Client ID (и Client Secret, если он есть) в поля ниже.")
            ForEach(redirectUris, id: \.self) { uri in
                HStack(spacing: 8) {
                    Text(uri).font(.footnote.monospaced()).textSelection(.enabled).frame(maxWidth: .infinity, alignment: .leading)
                    Button(copied == uri ? "Скопировано" : "Копировать") { copy(uri, uri) }
                        .buttonStyle(AniButtonStyle(primary: false))
                }
            }
            NoteText("Первый адрес принимает AniLot на ПК, второй (anilot://shikimori) открывает это приложение на iPhone и Android.")
            Button(copied == "all" ? "Скопировано" : "Копировать оба адреса") { copy(redirectBlock, "all") }
                .buttonStyle(AniButtonStyle())
            Button("Открыть страницу приложений") { Players.openURL("https://shikimori.io/oauth/applications") }
                .buttonStyle(AniButtonStyle(primary: false))
            TextField("Client ID", text: $clientId).textFieldStyle(.roundedBorder).textInputAutocapitalization(.never).autocorrectionDisabled()
            SecureField("Client Secret (если есть)", text: $clientSecret).textFieldStyle(.roundedBorder)
            HStack(spacing: 8) {
                Button("Сохранить") { Task { await saveCredentials(); message = "Сохранено" } }.buttonStyle(AniButtonStyle(primary: false))
                if state.authorized {
                    Button("Отключить") { Task { await Api.shikiSignOut(); await reload() } }.buttonStyle(AniButtonStyle(primary: false))
                } else {
                    Button("Войти через Shikimori") {
                        Task {
                            busy = true
                            defer { busy = false }
                            await saveCredentials()
                            // Проверка зеркал может занять несколько секунд — кнопка блокируется.
                            do { Players.openURL(try await Api.shikiAuthorizeUrl()) } catch { message = humanMessage(error) }
                        }
                    }.buttonStyle(AniButtonStyle()).disabled(busy)
                }
            }
            if state.authorized {
                Text("Подключён: \(state.nickname ?? "")").foregroundStyle(pal.success).fontWeight(.semibold)
            } else {
                TextField("Код или ссылка из адресной строки", text: $code).textFieldStyle(.roundedBorder).textInputAutocapitalization(.never).autocorrectionDisabled()
                NoteText("После подтверждения доступа AniLot откроется сам. Если этого не произошло, скопируйте адрес из адресной строки браузера (или код со страницы) и вставьте сюда.")
                Button("Подтвердить код") { exchange(code) }.buttonStyle(AniButtonStyle(primary: false)).disabled(code.isEmpty || busy)
            }

            GroupTitle("Синхронизация")
            Toggle("Переносить прогресс просмотра", isOn: Binding(
                get: { state.syncProgress },
                set: { v in state.syncProgress = v; Task { await app.set("sync_progress", v ? "true" : "false") } }
            )).tint(pal.accent)
            TextField("Ник на Shikimori (публичный список)", text: $nickname)
                .textFieldStyle(.roundedBorder).textInputAutocapitalization(.never).autocorrectionDisabled()
            HStack(spacing: 8) {
                Button("Импорт → Anixart") { startSync { try await Api.shikiImport(nickname) } }
                    .buttonStyle(AniButtonStyle()).disabled(status.running || nickname.isEmpty)
                Button("Экспорт → Shikimori") { startSync { try await Api.shikiExport() } }
                    .buttonStyle(AniButtonStyle(primary: false)).disabled(status.running || !state.authorized)
            }
            NoteText("Импорт публичного списка не требует входа в Shikimori, но нужен вход в Anixart. Экспорт требует авторизации в обоих сервисах.")

            if status.running || status.report != nil {
                VStack(alignment: .leading, spacing: 8) {
                    if status.running {
                        Text("\(status.step) · \(Int(status.progress * 100))%").fontWeight(.semibold)
                        ProgressView(value: status.progress)
                        Button("Остановить") { Task { await Api.shikiCancel() } }
                    } else {
                        Text(status.report ?? "").font(.footnote).foregroundStyle(status.failed ? pal.danger : pal.text)
                    }
                }
                .padding(14).frame(maxWidth: .infinity, alignment: .leading).aniCard()
            }
            if let message { Text(message).font(.footnote).foregroundStyle(pal.muted) }
        }
        .task {
            await reload()
            clientId = state.clientId; clientSecret = state.clientSecret; nickname = state.lastImportNickname
            status = (try? await Api.shikiStatus()) ?? SyncStatus()
        }
        // Возврат из браузера: anilot://shikimori?code=…
        .onChange(of: app.pendingShikiCode) { link in
            if let link { exchange(link); app.pendingShikiCode = nil }
        }
        .task(id: status.running) {
            while status.running {
                try? await Task.sleep(nanoseconds: 500_000_000)
                if let s = try? await Api.shikiStatus() { status = s }
            }
        }
        .onAppear {
            if let link = app.pendingShikiCode { exchange(link); app.pendingShikiCode = nil }
        }
    }

    private func reload() async { state = (try? await Api.shikiState()) ?? state }

    private func saveCredentials() async {
        await app.set("shikimori_client_id", jsonString(clientId.trimmingCharacters(in: .whitespaces)))
        await app.set("shikimori_client_secret", jsonString(clientSecret.trimmingCharacters(in: .whitespaces)))
        await reload()
    }

    private func exchange(_ input: String) {
        busy = true
        Task {
            do {
                let nick = try await Api.shikiExchangeCode(input)
                message = "Подключён Shikimori: \(nick)"
                code = ""
                await reload()
            } catch { message = humanMessage(error) }
            busy = false
        }
    }

    private func startSync(_ block: @escaping () async throws -> Void) {
        Task {
            do {
                try await block()
                var s = (try? await Api.shikiStatus()) ?? SyncStatus()
                s.running = true
                status = s
            } catch { message = humanMessage(error) }
        }
    }
}
