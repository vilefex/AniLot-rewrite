import SwiftUI
import UIKit

/// Единственная точка доступа к Rust-ядру (`Engine` — сгенерированный UniFFI-класс).
/// Вызовы блокирующие, поэтому выполняются вне главного потока.
enum Api {
    static let engine: Engine = {
        let base = FileManager.default.urls(for: .applicationSupportDirectory, in: .userDomainMask)[0]
        let dir = base.appendingPathComponent("anilot", isDirectory: true)
        try? FileManager.default.createDirectory(at: dir, withIntermediateDirectories: true)
        return Engine(dataDir: dir.path)
    }()

    private static func callOnce<T: Decodable>(_ f: @escaping (Engine) throws -> String) async throws -> T {
        try await Task.detached(priority: .userInitiated) { () throws -> T in
            let json = try f(engine)
            // Home starts several API requests at once. JSONDecoder is mutable and
            // isn't shared between worker threads; give each request its own instance.
            let decoder = JSONDecoder()
            decoder.keyDecodingStrategy = .convertFromSnakeCase
            return try decoder.decode(T.self, from: Data(json.utf8))
        }.value
    }

    /// Любой запрос: если сервер ответил «Сессия истекла (код 401)», ядро тихо входит заново по
    /// сохранённому паролю и запрос повторяется один раз. Раньше этот код просто показывался на каждом экране.
    static func call<T: Decodable>(_ f: @escaping (Engine) throws -> String) async throws -> T {
        do { return try await callOnce(f) }
        catch {
            guard isSessionExpired(error), await recover() else { throw error }
            return try await callOnce(f)
        }
    }

    static func run(_ f: @escaping (Engine) throws -> Void) async throws {
        do { try await Task.detached(priority: .userInitiated) { try f(engine) }.value }
        catch {
            guard isSessionExpired(error), await recover() else { throw error }
            try await Task.detached(priority: .userInitiated) { try f(engine) }.value
        }
    }

    static func isSessionExpired(_ e: Error) -> Bool { humanMessage(e).contains("(код 401)") }

    /// `true` — сессия жива (токен обновлён). `false` — войти заново нечем: приложение покажет форму входа.
    private static func recover() async -> Bool {
        let info: SessionInfo? = try? await callOnce { try $0.recoverSession() }
        if info?.authorized == true { return true }
        await MainActor.run { NotificationCenter.default.post(name: .anilotSessionExpired, object: nil) }
        return false
    }

    /// Проверка сохранённой сессии при запуске (с тихим повторным входом при необходимости).
    static func recoverSession() async throws -> SessionInfo { try await callOnce { try $0.recoverSession() } }

    // Аккаунт
    static func session() async throws -> SessionInfo { try await call { try $0.sessionInfo() } }
    static func signIn(_ login: String, _ password: String) async throws -> SessionInfo { try await call { try $0.signIn(login: login, password: password) } }
    static func signInSaved(_ login: String) async throws -> SessionInfo { try await call { try $0.signInSaved(login: login) } }
    static func savedAccounts() async throws -> [String] { try await call { try $0.savedAccounts() } }
    static func signOut() async throws { try await run { $0.signOut() } }

    // Каталог
    static func catalog(_ kind: String, page: Int = 0) async throws -> Page<Release> { try await call { try $0.catalog(kind: kind, pageNo: Int32(page)) } }
    static func recommendations(page: Int = 0) async throws -> Page<Release> { try await call { try $0.recommendations(pageNo: Int32(page), previousPage: 0) } }
    static func schedule() async throws -> [ScheduleDay] { try await call { try $0.schedule() } }
    static func search(_ q: String, page: Int) async throws -> Page<Release> { try await call { try $0.search(query: q, pageNo: Int32(page)) } }
    static func searchHistory() async throws -> [String] { try await call { try $0.searchHistory() } }
    static func clearSearchHistory() async throws { try await run { $0.clearSearchHistory() } }

    // Релиз
    static func release(_ id: Int64) async throws -> Release { try await call { try $0.release(id: id) } }
    static func randomRelease() async throws -> Release { try await call { try $0.randomRelease() } }
    static func comments(_ id: Int64, page: Int) async throws -> Page<Comment> { try await call { try $0.releaseComments(id: id, pageNo: Int32(page)) } }
    static func vote(_ id: Int64, _ stars: Int) async throws { try await run { try $0.vote(releaseId: id, stars: Int32(stars)) } }
    static func setListStatus(_ id: Int64, old: Int, new: Int) async throws {
        try await run { try $0.setListStatus(releaseId: id, oldStatus: Int32(old), status: Int32(new)) }
    }
    static func setFavorite(_ id: Int64, _ on: Bool) async throws { try await run { try $0.setFavorite(releaseId: id, on: on) } }

    static func replyComment(_ rid: Int64, _ text: String, spoiler: Bool, parent: Int64, replyTo: Int64) async throws {
        try await run { try $0.replyComment(releaseId: rid, message: text, spoiler: spoiler, parentId: parent, replyToProfileId: replyTo) }
    }
    static func commentReplies(_ id: Int64) async throws -> [Comment] { try await call { try $0.commentReplies(commentId: id) } }
    static func commentVote(_ id: Int64, _ vote: Int) async throws { try await run { try $0.commentVote(commentId: id, vote: Int32(vote)) } }
    static func profileComments(_ pid: Int64, _ kind: String, page: Int) async throws -> Page<Comment> {
        try await call { try $0.profileComments(profileId: pid, kind: kind, pageNo: Int32(page)) }
    }
    static func profileCollections(_ pid: Int64, page: Int) async throws -> Page<UserCollection> {
        try await call { try $0.profileCollections(profileId: pid, pageNo: Int32(page)) }
    }
    static func collectionReleases(_ id: Int64, page: Int) async throws -> Page<Release> {
        try await call { try $0.collectionReleases(collectionId: id, pageNo: Int32(page)) }
    }

    // Серии
    static func dubbers(_ rid: Int64) async throws -> [Dubber] { try await call { try $0.episodeTypes(releaseId: rid) } }
    static func sources(_ rid: Int64, _ type: Int64) async throws -> [Source] { try await call { try $0.episodeSources(releaseId: rid, typeId: type) } }
    static func episodes(_ rid: Int64, _ type: Int64, _ source: Int64) async throws -> [Episode] {
        try await call { try $0.episodes(releaseId: rid, typeId: type, sourceId: source) }
    }
    static func episodeTarget(_ rid: Int64, _ source: Int64, _ pos: Int) async throws -> Episode {
        try await call { try $0.episodeTarget(releaseId: rid, sourceId: source, position: Int32(pos)) }
    }
    static func resolve(_ url: String) async throws -> ResolvedMedia { try await call { try $0.resolve(pageUrl: url) } }
    static func markWatched(_ rid: Int64, _ source: Int64, _ pos: Int) async throws {
        try await run { try $0.markWatched(releaseId: rid, sourceId: source, position: Int32(pos)) }
    }
    static func rememberedSource(_ rid: Int64) async throws -> RememberedSource? { try await call { try $0.rememberedSource(releaseId: rid) } }
    static func rememberSource(_ rid: Int64, _ d: Dubber, _ s: Source) async throws {
        try await run { $0.rememberSource(releaseId: rid, typeId: d.id, typeName: d.name, sourceId: s.id, sourceName: s.name) }
    }

    // Списки и профиль
    static func myList(_ status: Int, page: Int) async throws -> Page<Release> { try await call { try $0.myList(status: Int32(status), pageNo: Int32(page)) } }
    static func favorites(page: Int) async throws -> Page<Release> { try await call { try $0.favorites(pageNo: Int32(page)) } }
    static func history(page: Int) async throws -> Page<Release> { try await call { try $0.history(pageNo: Int32(page)) } }
    static func profile(_ id: Int64) async throws -> Profile { try await call { try $0.profile(id: id) } }

    // Лента
    static func feed(page: Int, latest: Bool) async throws -> Page<Article> { try await call { try $0.feed(pageNo: Int32(page), latest: latest) } }
    static func article(_ id: Int64) async throws -> Article { try await call { try $0.article(id: id) } }

    // Настройки
    static func settings() async throws -> AppSettings { try await call { try $0.settings() } }
    static func setSetting(_ key: String, _ json: String) async throws -> AppSettings { try await call { try $0.setSetting(key: key, valueJson: json) } }
    static func clearImageCache() async -> UInt64 { await Task.detached { engine.clearImageCache() }.value }
    static func version() async -> String { await Task.detached { engine.version() }.value }
}

extension Notification.Name {
    /// Сессия Anixart недействительна, а сохранённого пароля нет — нужно показать вход.
    static let anilotSessionExpired = Notification.Name("anilot.sessionExpired")
}

func humanMessage(_ e: Error) -> String {
    if let f = e as? FfiError, case .Failed(let m) = f { return m }
    return e.localizedDescription
}

@MainActor
final class AppState: ObservableObject {
    @Published var session = SessionInfo()
    @Published var settings = AppSettings()
    /// Код OAuth из `anilot://shikimori?code=…` — забирает экран Shikimori.
    @Published var pendingShikiCode: String?
    /// Вкладка, которую нужно открыть (ссылка Shikimori открывает «Ещё»).
    @Published var selectedTab = 0
    /// Растёт после создания, правки и удаления коллекции — открытые списки перечитываются.
    @Published var collectionsVersion = 0
    /// Короткое всплывающее сообщение поверх всех экранов.
    @Published var notice: String?

    var authorized: Bool { session.authorized }
    var accent: Color {
        let v = Int(settings.accent)
        return Color(red: Double((v >> 16) & 0xFF) / 255, green: Double((v >> 8) & 0xFF) / 255, blue: Double(v & 0xFF) / 255)
    }

    /// Палитра desktop-версии для текущей темы и акцента.
    var pal: Palette { Palette.make(light: settings.theme == "Light", accent: accent) }

    func bootstrap() async {
        if let s = try? await Api.settings() { settings = s }
        // mpv на iOS нет — значение по умолчанию из ядра заменяем системным плеером
        if settings.player == "Mpv" { await set("player", "\"System\"") }
        if let s = try? await Api.session() { session = s }
        // Токен мог истечь, пока приложение было закрыто: проверяем и при необходимости входим заново.
        if session.authorized, let s = try? await Api.recoverSession() { session = s }
    }

    /// Перечитывает состояние входа (после истёкшей сессии и т. п.).
    func refreshSession() async {
        if let s = try? await Api.session() { session = s }
    }

    func set(_ key: String, _ json: String) async {
        if let s = try? await Api.setSetting(key, json) { settings = s }
    }
}

/// Запуск внешних плееров (в приложении нет собственного декодера).
enum Players {
    /// - Parameter onFailure: текст для пользователя, если ни один из вариантов запуска не открылся.
    @MainActor
    static func launch(url rawUrl: String, player: String, onFailure: @escaping (String) -> Void = { _ in }) {
        let url = sanitized(rawUrl)
        guard !url.isEmpty else { onFailure("Пустая ссылка на видео"); return }
        let enc = url.addingPercentEncoding(withAllowedCharacters: unreserved) ?? url
        switch player {
        case "CopyLink":
            UIPasteboard.general.string = url
        case "Vlc":
            open(["vlc-x-callback://x-callback-url/stream?url=\(enc)", "vlc://\(url)"], name: "VLC", copy: url, onFailure: onFailure)
        case "Outplayer":
            open(["outplayer://\(url)"], name: "Outplayer", copy: url, onFailure: onFailure)
        case "NPlayer":
            // nPlayer: схема `nplayer-` + исходная ссылка (`nplayer-https://…`).
            open(["nplayer-\(url)"], name: "nPlayer", copy: url, onFailure: onFailure)
        default:
            open([url], name: "Системный плеер", copy: url, onFailure: onFailure)
        }
    }

    private static let unreserved = CharacterSet(charactersIn: "ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789-._~")
    private static let urlSafe = CharacterSet(charactersIn: "ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789-._~:/?#[]@!$&'()*+,;=%")

    /// `URL(string:)` на iOS 16 возвращает nil для ссылок с пробелами, кириллицей и т. п. — тогда плеер молча не запускался.
    private static func sanitized(_ s: String) -> String {
        s.trimmingCharacters(in: .whitespacesAndNewlines).unicodeScalars.map { sc -> String in
            urlSafe.contains(sc) ? String(sc) : (String(sc).addingPercentEncoding(withAllowedCharacters: unreserved) ?? "")
        }.joined()
    }

    /// Пробует схемы по очереди. `canOpenURL` не используем: он требует `LSApplicationQueriesSchemes`
    /// и при любой неточности возвращал false, после чего ссылка уходила в Safari вместо плеера.
    @MainActor
    private static func open(_ candidates: [String], name: String, copy: String, onFailure: @escaping (String) -> Void) {
        guard let first = candidates.first else {
            UIPasteboard.general.string = copy
            onFailure("\(name) не установлен или не смог открыть ссылку. Ссылка на видео скопирована — вставьте её в плеер вручную.")
            return
        }
        guard let u = URL(string: first) else {
            open(Array(candidates.dropFirst()), name: name, copy: copy, onFailure: onFailure)
            return
        }
        UIApplication.shared.open(u, options: [:]) { ok in
            if !ok { Task { @MainActor in open(Array(candidates.dropFirst()), name: name, copy: copy, onFailure: onFailure) } }
        }
    }
}
