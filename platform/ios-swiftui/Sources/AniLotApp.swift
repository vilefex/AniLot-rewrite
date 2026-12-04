import SwiftUI

@main
struct AniLotApp: App {
    @StateObject private var app = AppState()

    var body: some Scene {
        WindowGroup {
            RootView()
                .environmentObject(app)
                .preferredColorScheme(app.settings.theme == "Light" ? .light : .dark)
                .tint(app.accent)
                .task { await app.bootstrap() }
        }
    }
}

enum Route: Hashable {
    case release(Int64)
    case article(Int64)
    case user(Int64)
    case schedule
    case settings
}

struct RootView: View {
    var body: some View {
        TabView {
            TabRoot { HomeView() }.tabItem { Label("Главная", systemImage: "house") }
            TabRoot { FeedView() }.tabItem { Label("Лента", systemImage: "newspaper") }
            TabRoot { SearchView() }.tabItem { Label("Поиск", systemImage: "magnifyingglass") }
            TabRoot { BookmarksView() }.tabItem { Label("Закладки", systemImage: "bookmark") }
            TabRoot { ProfileView(userId: nil) }.tabItem { Label("Профиль", systemImage: "person.crop.circle") }
        }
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
                case .schedule: ScheduleView()
                case .settings: SettingsView()
                }
            }
        }
    }
}
