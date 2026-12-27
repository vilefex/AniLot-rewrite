import SwiftUI

@main
struct AniLotApp: App {
    @StateObject private var app = AppState()
    @StateObject private var downloads = DownloadStore()

    var body: some Scene {
        WindowGroup {
            RootView()
                .environmentObject(app)
                .environmentObject(downloads)
                .environment(\.pal, app.pal)
                .preferredColorScheme(app.settings.theme == "Light" ? .light : .dark)
                .tint(app.accent)
                .task {
                    await app.bootstrap()
                    // Очередь загрузок живёт в Rust-ядре; здесь только опрос её состояния.
                    downloads.start()
                }
                .onReceive(NotificationCenter.default.publisher(for: .anilotSessionExpired)) { _ in
                    Task { await app.refreshSession() }
                }
                // Возврат из OAuth Shikimori: anilot://shikimori?code=…
                .onOpenURL { url in
                    guard url.scheme == "anilot", url.host == "shikimori" else { return }
                    app.pendingShikiCode = url.absoluteString
                    app.selectedTab = 4
                }
        }
    }
}

enum Route: Hashable {
    case release(Int64)
    case article(Int64)
    case user(Int64)
    case channel(Int64)
    case friends(Int64)
    case catalog(String)
    case schedule
    case settings
    case downloads
    case profile
    case login
    case settingsPage(SettingsSection)
    case comments(Int64)
    case voiceovers(Int64)
    case episodes(Int64, Dubber)
    case userComments(Int64)
    case collections(Int64)
    case collection(Int64)
    case collectionsHub
    /// 0 — новая коллекция.
    case collectionEditor(Int64)
    case collectionComments(Int64)
}

enum SettingsSection: Hashable { case account, appearance, playback, downloads, network, shikimori, about }

/// Программный переход по тому же стеку, что и обычные ссылки.
private struct PushRouteKey: EnvironmentKey { static let defaultValue: (Route) -> Void = { _ in } }
extension EnvironmentValues {
    var pushRoute: (Route) -> Void {
        get { self[PushRouteKey.self] }
        set { self[PushRouteKey.self] = newValue }
    }
}

/// Замена верхнего экрана стека (редактор новой коллекции → её страница).
private struct ReplaceRouteKey: EnvironmentKey { static let defaultValue: (Route) -> Void = { _ in } }
extension EnvironmentValues {
    var replaceRoute: (Route) -> Void {
        get { self[ReplaceRouteKey.self] }
        set { self[ReplaceRouteKey.self] = newValue }
    }
}

struct RootView: View {
    @EnvironmentObject var app: AppState
    @Environment(\.pal) private var pal

    var body: some View {
        // На iPhone в нижней панели помещается пять вкладок: профиль, загрузки и настройки собраны в «Ещё».
        TabView(selection: $app.selectedTab) {
            TabRoot { HomeView() }.tabItem { Label("Главная", systemImage: "house") }.tag(0)
            TabRoot { FeedView() }.tabItem { Label("Лента", systemImage: "newspaper") }.tag(1)
            TabRoot { SearchView() }.tabItem { Label("Поиск", systemImage: "magnifyingglass") }.tag(2)
            TabRoot { BookmarksView() }.tabItem { Label("Закладки", systemImage: "bookmark") }.tag(3)
            TabRoot { MoreView() }.tabItem { Label("Ещё", systemImage: "ellipsis.circle") }.tag(4)
        }
        .toolbarBackground(pal.surface, for: .tabBar)
        .toolbarBackground(.visible, for: .tabBar)
        .overlay(alignment: .bottom) {
            if let notice = app.notice {
                Text(notice)
                    .font(.footnote)
                    .multilineTextAlignment(.center)
                    .padding(.horizontal, 16).padding(.vertical, 10)
                    .background(pal.surface2, in: Capsule())
                    .padding(.horizontal, 24).padding(.bottom, 64)
                    .allowsHitTesting(false)
                    .task(id: notice) {
                        try? await Task.sleep(nanoseconds: 2_500_000_000)
                        if !Task.isCancelled { app.notice = nil }
                    }
            }
        }
    }
}

struct TabRoot<Content: View>: View {
    private let content: Content
    @State private var path: [Route] = []
    init(@ViewBuilder content: () -> Content) { self.content = content() }

    var body: some View {
        NavigationStack(path: $path) {
            content.navigationDestination(for: Route.self) { route in
                switch route {
                case .release(let id): ReleaseView(id: id)
                case .article(let id): ArticleView(id: id)
                case .user(let id): ProfileView(userId: id)
                case .channel(let id): ChannelView(id: id)
                case .friends(let id): FriendsView(id: id)
                case .catalog(let kind): CatalogView(kind: kind)
                case .schedule: ScheduleView()
                case .settings: SettingsView()
                case .downloads: DownloadsView()
                case .profile: ProfileView(userId: nil)
                case .login: LoginView().aniScreen()
                case .settingsPage(let section): SettingsSectionView(section: section)
                case .comments(let id): CommentsView(releaseId: id)
                case .voiceovers(let id): VoiceoversView(releaseId: id)
                case .episodes(let id, let dubber): EpisodesView(releaseId: id, dubber: dubber)
                case .userComments(let id): UserCommentsView(profileId: id)
                case .collections(let id): CollectionsView(profileId: id)
                case .collection(let id): CollectionDetailView(id: id).id(id)
                case .collectionsHub: CollectionsHubView()
                case .collectionEditor(let id): CollectionEditorView(id: id)
                case .collectionComments(let id): CommentsView(releaseId: id, collection: true)
                }
            }
        }
        .environment(\.pushRoute, { (route: Route) in path.append(route) })
        .environment(\.replaceRoute, { (route: Route) in
            if !path.isEmpty { path[path.count - 1] = route }
        })
    }
}
