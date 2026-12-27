import SwiftUI
import UIKit

/// Остальные функции desktop-приложения (см. `platform/ffi/src/extra.rs`).
extension Api {
    // Вкладка «Коллекции»
    static func collections(sort: Int, page: Int) async throws -> Page<UserCollection> { try await call { try $0.collections(sort: Int32(sort), pageNo: Int32(page)) } }
    static func searchCollections(_ query: String, page: Int) async throws -> Page<UserCollection> { try await call { try $0.searchCollections(query: query, pageNo: Int32(page)) } }
    static func myCollections(page: Int) async throws -> Page<UserCollection> { try await call { try $0.myCollections(pageNo: Int32(page)) } }
    static func favoriteCollections(page: Int) async throws -> Page<UserCollection> { try await call { try $0.favoriteCollections(pageNo: Int32(page)) } }
    static func collection(_ id: Int64) async throws -> UserCollection { try await call { try $0.collection(id: id) } }
    static func setCollectionFavorite(_ id: Int64, _ on: Bool) async throws { try await run { try $0.setCollectionFavorite(id: id, on: on) } }
    static func deleteCollection(_ id: Int64) async throws { try await run { try $0.deleteCollection(id: id) } }
    static func myCollectionReleases(_ id: Int64) async throws -> [Release] { try await call { try $0.myCollectionReleases(id: id) } }
    static func searchCollectionReleases(_ query: String) async throws -> Page<Release> { try await call { try $0.searchCollectionReleases(query: query) } }
    static func saveCollection(_ id: Int64, title: String, description: String, isPrivate: Bool, releaseIds: [Int64]) async throws -> Int64 {
        final class Box: @unchecked Sendable { var value: Int64 = 0 }
        let box = Box()
        try await run { box.value = try $0.saveCollection(id: id, title: title, description: description, isPrivate: isPrivate, releaseIds: releaseIds) }
        return box.value
    }
    static func collectionComments(_ id: Int64, page: Int) async throws -> Page<Comment> { try await call { try $0.collectionComments(id: id, pageNo: Int32(page)) } }
    static func replyCollectionComment(_ id: Int64, _ text: String, spoiler: Bool, parent: Int64, replyTo: Int64) async throws {
        try await run { try $0.replyCollectionComment(collectionId: id, message: text, spoiler: spoiler, parentId: parent, replyToProfileId: replyTo) }
    }
    static func collectionCommentReplies(_ id: Int64) async throws -> [Comment] { try await call { try $0.collectionCommentReplies(commentId: id) } }
    static func collectionCommentVote(_ id: Int64, _ vote: Int) async throws { try await run { try $0.collectionCommentVote(commentId: id, vote: Int32(vote)) } }

    static func forgetAccount(_ login: String) async throws { try await run { $0.forgetAccount(login: login) } }

    static func markAllWatched(_ rid: Int64, _ source: Int64) async throws { try await run { try $0.markAllWatched(releaseId: rid, sourceId: source) } }

    // Главная
    static func interesting() async throws -> [Interesting] { try await call { try $0.interesting() } }
    static func watching(page: Int = 0) async throws -> Page<Release> { try await call { try $0.discoverWatching(pageNo: Int32(page)) } }
    static func discussing() async throws -> Page<Release> { try await call { try $0.discoverDiscussing() } }
    static func releaseVideos(_ id: Int64) async throws -> [VideoBlock] { try await call { try $0.releaseVideos(id: id) } }

    // Профили, друзья
    static func profileList(_ pid: Int64, _ status: Int, page: Int) async throws -> Page<Release> {
        try await call { try $0.profileList(profileId: pid, status: Int32(status), pageNo: Int32(page)) }
    }
    static func profileVotes(_ pid: Int64, page: Int) async throws -> Page<Release> { try await call { try $0.profileVotes(profileId: pid, pageNo: Int32(page)) } }
    static func friends(_ pid: Int64, page: Int) async throws -> Page<Profile> { try await call { try $0.friends(profileId: pid, pageNo: Int32(page)) } }
    static func searchProfiles(_ query: String, page: Int) async throws -> Page<Profile> { try await call { try $0.searchProfiles(query: query, pageNo: Int32(page)) } }
    /// Новый статус дружбы (nil — никаких отношений).
    static func friendRequest(_ pid: Int64, send: Bool) async throws -> Int? {
        let v: Int32 = try await Task.detached(priority: .userInitiated) { try engine.friendRequest(profileId: pid, send: send) }.value
        return v >= 0 ? Int(v) : nil
    }

    // Лента, каналы
    static func articleVote(_ id: Int64, _ vote: Int) async throws { try await run { try $0.articleVote(id: id, vote: Int32(vote)) } }
    static func articleComments(_ id: Int64, page: Int) async throws -> Page<Comment> { try await call { try $0.articleComments(id: id, pageNo: Int32(page)) } }
    static func addArticleComment(_ id: Int64, _ message: String) async throws { try await run { try $0.addArticleComment(articleId: id, message: message) } }
    static func channel(_ id: Int64) async throws -> ChannelFull { try await call { try $0.channel(id: id) } }
    static func channelArticles(_ id: Int64, page: Int) async throws -> Page<Article> { try await call { try $0.channelArticles(id: id, pageNo: Int32(page)) } }
    static func channelSubscribe(_ id: Int64, _ on: Bool) async throws { try await run { try $0.channelSubscribe(id: id, on: on) } }
    static func channelsSubscribed(page: Int) async throws -> Page<ChannelFull> { try await call { try $0.channelsSubscribed(pageNo: Int32(page)) } }
    static func channelsRecommended(page: Int) async throws -> Page<ChannelFull> { try await call { try $0.channelsRecommended(pageNo: Int32(page)) } }

    // Загрузки
    static func downloadEnqueue(_ r: Release, _ s: Source, _ ep: Episode, quality: String = "") async throws -> Bool {
        let id: UInt64 = await Task.detached(priority: .userInitiated) {
            engine.downloadEnqueue(releaseId: r.id, releaseTitle: r.title, image: r.image, sourceId: s.id,
                                   position: Int32(ep.position), episodeName: ep.displayName, episodeUrl: ep.url, quality: quality)
        }.value
        return id != 0
    }
    static func downloadJobs() async throws -> [DownloadJob] { try await call { try $0.downloadJobs() } }
    static func downloadCancel(_ id: Int64) async { await Task.detached { engine.downloadCancel(id: UInt64(id)) }.value }
    static func downloadRetry(_ id: Int64) async { _ = await Task.detached { engine.downloadRetry(id: UInt64(id)) }.value }
    static func downloadClearFinished() async { await Task.detached { engine.downloadClearFinished() }.value }
    static func downloads() async throws -> [DownloadGroup] { try await call { try $0.downloads() } }
    static func downloadedPath(_ rid: Int64, _ sid: Int64, _ pos: Int) async -> String? {
        await Task.detached { engine.downloadedPath(releaseId: rid, sourceId: sid, position: Int32(pos)) }.value
    }
    static func downloadRemove(_ path: String) async { await Task.detached { engine.downloadRemove(path: path) }.value }
    static func downloadsSize() async -> Int64 { Int64(await Task.detached { engine.downloadsSize() }.value) }
    static func imageCacheSize() async -> Int64 { Int64(await Task.detached { engine.imageCacheSize() }.value) }

    // AniSkip (nil — выключен, MAL ID не найден или меток нет)
    static func aniskip(_ rid: Int64, _ episode: Int) async -> SkipMarkers? {
        try? await call { try $0.aniskip(releaseId: rid, episode: Int32(episode)) }
    }

    // Shikimori
    static func shikiState() async throws -> ShikiState { try await call { try $0.shikiState() } }
    static func shikiAuthorizeUrl() async throws -> String { try await Task.detached { try engine.shikiAuthorizeUrl() }.value }
    static func shikiExchangeCode(_ input: String) async throws -> String { try await Task.detached { try engine.shikiExchangeCode(input: input) }.value }
    static func shikiSignOut() async { await Task.detached { engine.shikiSignOut() }.value }
    static func shikiImport(_ nickname: String) async throws { try await run { try $0.shikiImport(nickname: nickname) } }
    static func shikiExport() async throws { try await run { try $0.shikiExport() } }
    static func shikiStatus() async throws -> SyncStatus { try await call { try $0.shikiStatus() } }
    static func shikiCancel() async { await Task.detached { engine.shikiCancel() }.value }

    // Обновления
    static func checkUpdate() async throws -> UpdateInfo { try await call { try $0.checkUpdate() } }
}

extension Players {
    /// Контроллер «Открыть в…» нужно удерживать, пока меню на экране.
    @MainActor private static var interaction: UIDocumentInteractionController?

    /// Скачанная серия лежит в песочнице приложения. В iOS нет «плеера по умолчанию», поэтому файл
    /// отдаётся системному меню «Открыть в…»: оно показывает установленные видеоплееры (VLC, Infuse,
    /// nPlayer, Outplayer…). Если подходящих приложений нет — открывается общее меню «Поделиться».
    @MainActor
    static func openFile(path: String) {
        guard let scene = UIApplication.shared.connectedScenes.first as? UIWindowScene,
              var top = scene.windows.first(where: { $0.isKeyWindow })?.rootViewController else { return }
        while let presented = top.presentedViewController { top = presented }
        let url = URL(fileURLWithPath: path)
        let anchor = CGRect(x: top.view.bounds.midX, y: top.view.bounds.midY, width: 0, height: 0)
        let controller = UIDocumentInteractionController(url: url)
        interaction = controller
        if controller.presentOpenInMenu(from: anchor, in: top.view, animated: true) { return }
        interaction = nil
        let vc = UIActivityViewController(activityItems: [url], applicationActivities: nil)
        vc.popoverPresentationController?.sourceView = top.view
        vc.popoverPresentationController?.sourceRect = anchor
        top.present(vc, animated: true)
    }

    @MainActor
    static func openURL(_ s: String) {
        if let u = URL(string: s) { UIApplication.shared.open(u) }
    }
}
