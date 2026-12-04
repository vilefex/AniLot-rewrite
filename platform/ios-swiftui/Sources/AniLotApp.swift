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
    }
}

struct TabRoot<Content: View>: View {
    private let content: Content
    init(@ViewBuilder content: () -> Content) { self.content = content() }

    var body: some View {
        NavigationStack {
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
                }
            }
        }
    }
}
