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

    static func call<T: Decodable>(_ f: @escaping (Engine) throws -> String) async throws -> T {
        try await Task.detached(priority: .userInitiated) { () throws -> T in
            let json = try f(engine)
            // Home starts several API requests at once. JSONDecoder is mutable and
            // isn't shared between worker threads; give each request its own instance.
            let decoder = JSONDecoder()
            decoder.keyDecodingStrategy = .convertFromSnakeCase
            return try decoder.decode(T.self, from: Data(json.utf8))
        }.value
    }

    static func run(_ f: @escaping (Engine) throws -> Void) async throws {
        try await Task.detached(priority: .userInitiated) { try f(engine) }.value
    }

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
    static func addComment(_ id: Int64, _ text: String) async throws { try await run { try $0.addComment(releaseId: id, message: text, spoiler: false) } }
    static func vote(_ id: Int64, _ stars: Int) async throws { try await run { try $0.vote(releaseId: id, stars: Int32(stars)) } }
    static func setListStatus(_ id: Int64, old: Int, new: Int) async throws {
        try await run { try $0.setListStatus(releaseId: id, oldStatus: Int32(old), status: Int32(new)) }
    }
    static func setFavorite(_ id: Int64, _ on: Bool) async throws { try await run { try $0.setFavorite(releaseId: id, on: on) } }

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
    }

    func set(_ key: String, _ json: String) async {
        if let s = try? await Api.setSetting(key, json) { settings = s }
    }
}

/// Запуск внешних плееров (в приложении нет собственного декодера).
enum Players {
    @MainActor
    static func launch(url: String, player: String) {
        let enc = url.addingPercentEncoding(withAllowedCharacters: .alphanumerics) ?? url
        switch player {
        case "Vlc": open("vlc-x-callback://x-callback-url/stream?url=\(enc)", fallback: url)
        case "Outplayer": open("outplayer://\(url)", fallback: url)
        case "NPlayer": open("nplayer-\(url)", fallback: url)
        case "CopyLink": UIPasteboard.general.string = url
        default: open(url, fallback: url)
        }
    }

    @MainActor
    private static func open(_ scheme: String, fallback: String) {
        if let u = URL(string: scheme), UIApplication.shared.canOpenURL(u) {
            UIApplication.shared.open(u)
        } else if let f = URL(string: fallback) {
            UIApplication.shared.open(f)
        }
    }
}
