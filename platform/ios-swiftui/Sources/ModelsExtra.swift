import Foundation

// Модели функций, перенесённых с desktop: загрузки, AniSkip, Shikimori, обновления, каналы.
// Ключи приходят из Rust в snake_case (JSONDecoder.convertFromSnakeCase).

struct Interesting: Codable {
    var id: Int64
    /// 1 — релиз, 2 — ссылка, 3 — коллекция.
    var type: Int
    var title: String
    var description: String
    var image: String
    var action: String
}

struct Video: Codable {
    var id: Int64
    var title: String
    var image: String
    var url: String
    var playerUrl: String
    var category: Named?
    var hosting: Named?
}

struct VideoBlock: Codable {
    var category: Named?
    var videos: [Video]
}

struct ChannelFull: Codable, Identifiable {
    var id: Int64
    var title: String
    var description: String
    var avatar: String
    var cover: String
    var subscriberCount: Int
    var articleCount: Int
    var blogProfileId: Int64
    var isSubscribed: Bool
    var isVerified: Bool
    var isBlog: Bool
}

// ───── Загрузки ─────

struct DownloadJob: Codable, Identifiable {
    var id: Int64
    var releaseId: Int64
    var releaseTitle: String
    var image: String
    var sourceId: Int64
    var position: Int
    var episodeName: String
    /// queued / preparing / downloading / done / failed / cancelled
    var phase: String
    var progress: Double
    var error: String

    var active: Bool { phase == "queued" || phase == "preparing" || phase == "downloading" }
    var phaseText: String {
        switch phase {
        case "queued": return "В очереди"
        case "preparing": return "Подготовка…"
        case "downloading": return "Загрузка \(Int(progress * 100))%"
        case "done": return "Готово"
        case "cancelled": return "Отменено"
        default: return "Ошибка: \(error)"
        }
    }
}

struct DownloadedEpisode: Codable, Identifiable {
    var releaseId: Int64
    var releaseTitle: String
    var image: String
    var sourceId: Int64
    var position: Int
    var episodeName: String
    var path: String
    var size: Int64
    var savedAt: Double
    var malId: Int64?
    var id: String { path }
}

struct DownloadGroup: Codable, Identifiable {
    var title: String
    var items: [DownloadedEpisode]
    var id: String { title }
}

// ───── AniSkip, Shikimori, обновления ─────

struct SkipMarkers: Codable {
    var malId: Int64
    var opening: [Double]?
    var ending: [Double]?
    var recap: [Double]?

    var isEmpty: Bool { opening == nil && ending == nil && recap == nil }

    func describe() -> String {
        var parts: [String] = []
        if let r = recap, r.count == 2 { parts.append("рекап \(clock(r[0]))–\(clock(r[1]))") }
        if let o = opening, o.count == 2 { parts.append("опенинг \(clock(o[0]))–\(clock(o[1]))") }
        if let e = ending, e.count == 2 { parts.append("эндинг \(clock(e[0]))–\(clock(e[1]))") }
        return parts.joined(separator: " · ")
    }
}

struct ShikiState: Codable {
    var authorized: Bool = false
    var nickname: String?
    var clientId: String = ""
    var clientSecret: String = ""
    var redirectUri: String = ""
    /// Оба Redirect URI (ПК и телефон), которые нужно вписать в приложение Shikimori.
    var redirectUris: [String] = []
    /// Те же адреса одним текстом — по одному на строку (для буфера обмена).
    var redirectBlock: String = ""
    var lastImportNickname: String = ""
    var syncProgress: Bool = true
}

struct SyncStatus: Codable {
    var running: Bool = false
    var kind: String = ""
    var step: String = ""
    var progress: Double = 0
    var report: String?
    var failed: Bool = false
}

struct UpdateInfo: Codable {
    var configured: Bool
    var current: String?
    var isNewer: Bool?
    var tag: String?
    var name: String?
    var notes: String?
    var pageUrl: String?
    var assetUrl: String?
    var assetName: String?
}
