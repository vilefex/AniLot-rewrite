import Foundation

// Модели `anilot-core` приходят из Rust в snake_case (JSONDecoder.convertFromSnakeCase).

struct Named: Codable, Hashable { var id: Int64; var name: String }

struct Release: Codable, Identifiable {
    var id: Int64
    var titleRu: String
    var titleOriginal: String
    var titleAlt: String
    var image: String
    var description: String
    var year: String
    var episodesTotal: Int
    var episodesReleased: Int
    var genres: String
    var country: String
    var studio: String
    var director: String
    var duration: Int
    var ageRating: Int
    var grade: Double
    var voteCount: Int
    var myVote: Int
    var commentCount: Int
    var favoriteCount: Int
    var profileListStatus: Int
    var isFavorite: Bool
    var status: Named?
    var category: Named?
    var screenshotImages: [String]
    var relatedReleases: [Release]
    var recommendedReleases: [Release]
    var vote1Count: Int?
    var vote2Count: Int?
    var vote3Count: Int?
    var vote4Count: Int?
    var vote5Count: Int?
    var watchingCount: Int?
    var planCount: Int?
    var completedCount: Int?
    var holdOnCount: Int?
    var droppedCount: Int?
    // Необязательные: старые сохранённые данные без этих полей по-прежнему декодируются.
    var source: String?
    var isPlayDisabled: Bool?

    var title: String {
        if !titleRu.isEmpty { return titleRu }
        if !titleOriginal.isEmpty { return titleOriginal }
        return titleAlt
    }

    var episodesText: String {
        if episodesTotal > 0 && episodesReleased > 0 { return "\(episodesReleased) / \(episodesTotal) эп." }
        if episodesTotal > 0 { return "\(episodesTotal) эп." }
        if episodesReleased > 0 { return "\(episodesReleased) эп." }
        return ""
    }
}

struct Page<T: Decodable>: Decodable {
    var items: [T]
    var page: Int
    var totalPages: Int
    var totalCount: Int64
    var hasNext: Bool
}

struct ScheduleDay: Codable, Identifiable {
    var label: String
    var items: [Release]
    var id: String { label }
}

struct Dubber: Codable, Identifiable, Hashable { var id: Int64; var name: String; var icon: String?; var viewCount: Int?; var episodesCount: Int? }
struct Source: Codable, Identifiable, Hashable { var id: Int64; var name: String; var episodesCount: Int? }

struct Episode: Codable, Identifiable {
    var id: Int64
    var position: Int
    var name: String
    var url: String
    var isFiller: Bool
    var isWatched: Bool
    var displayName: String { name.trimmingCharacters(in: .whitespaces).isEmpty ? "\(position) серия" : name }
}

/// Автор / профиль в комментариях и статьях — только то, что нужно интерфейсу.
struct Author: Codable {
    var id: Int64?
    var login: String?
    var avatar: String?
}

struct Profile: Codable, Identifiable {
    var id: Int64
    var login: String
    var avatar: String
    var status: String
    var watchingCount: Int
    var planCount: Int
    var completedCount: Int
    var holdOnCount: Int
    var droppedCount: Int
    var friendCount: Int
    var commentCount: Int
    var watchedEpisodeCount: Int
    var watchedTime: Int64
    // Поля ниже добавлены для экрана профиля как на desktop; опциональны, чтобы разбор был «мягким».
    var isMe: Bool?
    var isOnline: Bool?
    var registerDate: Int64?
    var lastActivityTime: Int64?
    var collectionCount: Int?
    var favoriteCount: Int?
    /// nil — никаких отношений, 0 — заявку отправил я, 1 — прислал этот человек, 2 — друзья.
    var friendStatus: Int?
    var vkPage: String?
    var tgPage: String?
    var instPage: String?
    var ttPage: String?
    var discordPage: String?
    var isBlocked: Bool?
    var isMeBlocked: Bool?
    var isBanned: Bool?
    var history: [Release]?
}

struct Comment: Codable, Identifiable {
    var id: Int64
    var message: String
    var isSpoiler: Bool
    var isDeleted: Bool
    var profile: Author?
    var timestamp: Int64?
    var isEdited: Bool?
    /// Мой голос: 0, 1 (лайк) или 2 (дизлайк).
    var vote: Int?
    var voteCount: Int?
    var replyCount: Int?
    var release: CommentTarget?
    var collection: CommentTarget?
    var article: CommentTarget?
}

struct CommentTarget: Codable { var id: Int64; var titleRu: String?; var title: String? }

struct UserCollection: Codable, Identifiable {
    var id: Int64
    var title: String
    var description: String
    var image: String
    var releaseCount: Int
    var favoritesCount: Int
    var commentCount: Int
    var isPrivate: Bool
    var creator: Author?
    var creationDate: Int64?
    var lastUpdateDate: Int64?
    var isFavorite: Bool?
    /// Своя картинка или постер первого релиза (считает ядро).
    var cover: String?
    var isMine: Bool?
}

struct ChannelInfo: Codable { var id: Int64?; var title: String? }

struct Block: Codable, Identifiable {
    var type: String
    var text: String?
    var caption: String?
    var level: Int?
    var ordered: Bool?
    var items: [String]?
    var urls: [String]?
    var url: String?
    var title: String?
    /// Идентификатор создаётся один раз при разборе. Раньше это было вычисляемое свойство `UUID().uuidString`:
    /// на каждый пересчёт `body` все блоки статьи получали новые id, SwiftUI пересоздавал их заново
    /// (вместе с картинками), и экран статьи из ленты зависал.
    let id = UUID()
    enum CodingKeys: String, CodingKey { case type, text, caption, level, ordered, items, urls, url, title }
}

struct Article: Codable, Identifiable {
    var id: Int64
    var author: Author?
    var channel: ChannelInfo?
    var commentCount: Int
    var voteCount: Int
    /// Мой голос: 1 — «за», 2 — «против», 0 — нет.
    var vote: Int?
    var creationDate: Int64?
    var preview: String
    var firstImage: String?
    var blocks: [Block]
}

struct StreamVariant: Codable, Identifiable { var label: String; var url: String; var id: String { url } }
struct HeaderPair: Codable { var name: String; var value: String }
struct SubTrack: Codable { var label: String; var url: String }

struct ResolvedMedia: Codable {
    var provider: String
    var variants: [StreamVariant]
    var headers: [HeaderPair]
    var subtitles: [SubTrack]
    var picked: String?
}

struct RememberedSource: Codable { var typeId: Int64; var sourceId: Int64 }

struct SessionInfo: Codable {
    var authorized: Bool = false
    var profileId: Int64 = 0
    var login: String = ""
}

struct AppSettings: Codable {
    var theme: String = "Dark"
    var accent: Int64 = 0xFF8A1F
    var player: String = "System"
    var preferredQuality: String = "1080"
    /// `ask` — спрашивать при каждой загрузке, иначе `auto` или число (`2160`, `1080`…).
    var downloadQuality: String = "ask"
    /// Открывать скачанные серии через системное меню «Открыть в…» (VLC, Infuse, nPlayer…).
    var openDownloadsInSystemPlayer: Bool = true
    var playbackSpeed: Double = 1.0
    var autoNext: Bool = true
    var aniskip: Bool = true
    var autoSkip: Bool = true
    var savePosition: Bool = true
    var markWatched: Bool = true
    var syncProgress: Bool = true
    var rememberSource: Bool = true
    var rememberPassword: Bool = true
    var maxCacheBytes: Int64 = 512 * 1024 * 1024
    var alternativeConnection: Bool = false
    var imageProxyEnabled: Bool = true
    var imageProxy: String = ""
    var lastImportNickname: String = ""
    var lastUpdateCheck: Double = 0
}

// MARK: - Качество

/// Качества для настроек, от лучшего к худшему; «auto» — лучшее из доступных.
let qualityOptions = ["2160", "1440", "1080", "720", "480", "360", "auto"]

func qualityLabel(_ q: String) -> String {
    let n = q.trimmingCharacters(in: .whitespaces).replacingOccurrences(of: "p", with: "")
    switch n {
    case "auto", "": return "Авто"
    case "ask": return "Спрашивать"
    case "2160": return "2160p (4K)"
    case "1440": return "1440p (2K)"
    default: return "\(n)p"
    }
}

/// Качества, которые реально есть у серии, для окна выбора качества загрузки.
func downloadQualityOptions(_ media: ResolvedMedia) -> [String] {
    var labels: [String] = []
    for v in media.variants where v.label != "auto" && v.label != "file" && !labels.contains(v.label) { labels.append(v.label) }
    labels.sort { (Int($0) ?? 0) > (Int($1) ?? 0) }
    return labels + ["auto"]
}
