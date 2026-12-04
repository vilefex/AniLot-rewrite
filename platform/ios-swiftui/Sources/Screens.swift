import SwiftUI

// ───────────────────────── Главная ─────────────────────────

struct HomeView: View {
    @EnvironmentObject var app: AppState
    @State private var openId: Int64?
    @State private var errorText: String?

    private let sections: [(String, String)] = [
        ("ongoing", "Онгоинги"), ("announced", "Анонсы"), ("popular", "Популярное"),
        ("finished", "Вышедшее"), ("movies", "Фильмы"), ("ova", "OVA"),
    ]

    var body: some View {
        ScrollView {
            LazyVStack(alignment: .leading, spacing: 0) {
                if app.authorized {
                    row(title: "Рекомендации", key: "rec") { try await Api.recommendations().items }
                }
                ForEach(sections, id: \.0) { kind, label in
                    row(title: label, key: kind) { try await Api.catalog(kind).items }
                }
            }
            .padding(.bottom, 16)
        }
        .navigationTitle("AniLot")
        .toolbar {
            ToolbarItemGroup(placement: .navigationBarTrailing) {
                NavigationLink(value: Route.schedule) { Image(systemName: "calendar") }
                Button { Task { await random() } } label: { Image(systemName: "dice") }
            }
        }
        .navigationDestination(isPresented: Binding(get: { openId != nil }, set: { if !$0 { openId = nil } })) {
            if let id = openId { ReleaseView(id: id) }
        }
        .alert("Ошибка", isPresented: Binding(get: { errorText != nil }, set: { if !$0 { errorText = nil } })) {
            Button("OK", role: .cancel) {}
        } message: { Text(errorText ?? "") }
    }

    @ViewBuilder
    private func row(title: String, key: String, load: @escaping () async throws -> [Release]) -> some View {
        SectionTitle(title)
        Loadable(id: key, load: load) { ReleaseStrip(items: $0) }
            .frame(height: 230)
    }

    private func random() async {
        do { openId = try await Api.randomRelease().id } catch { errorText = humanMessage(error) }
    }
}

struct ScheduleView: View {
    @State private var sel = 0

    var body: some View {
        Loadable(id: "schedule", load: { try await Api.schedule() }) { days in
            VStack(spacing: 0) {
                ScrollView(.horizontal, showsIndicators: false) {
                    HStack {
                        ForEach(Array(days.enumerated()), id: \.offset) { i, d in
                            Button(d.label) { sel = i }
                                .buttonStyle(.bordered)
                                .tint(sel == i ? .accentColor : .gray)
                        }
                    }.padding(12)
                }
                ScrollView {
                    LazyVGrid(columns: [GridItem(.adaptive(minimum: 108), spacing: 10)], spacing: 12) {
                        let items = days.indices.contains(sel) ? days[sel].items : []
                        ForEach(Array(items.enumerated()), id: \.offset) { _, r in ReleaseCard(r: r) }
                    }.padding(12)
                }
            }
        }
        .navigationTitle("Расписание")
        .navigationBarTitleDisplayMode(.inline)
    }
}

// ───────────────────────── Поиск ─────────────────────────

struct SearchView: View {
    @State private var text = ""
    @State private var submitted = ""
    @State private var history: [String] = []

    var body: some View {
        Group {
            if submitted.isEmpty {
                List {
                    if !history.isEmpty {
                        Section {
                            ForEach(history, id: \.self) { q in
                                Button(q) { text = q; submitted = q }.foregroundStyle(.primary)
                            }
                        } header: {
                            HStack {
                                Text("История")
                                Spacer()
                                Button("Очистить") { Task { try? await Api.clearSearchHistory(); history = [] } }
                            }
                        }
                    }
                }
                .listStyle(.plain)
            } else {
                PagedGrid { try await Api.search(submitted, page: $0) }.id(submitted)
            }
        }
        .navigationTitle("Поиск")
        .searchable(text: $text, prompt: "Поиск аниме")
        .onSubmit(of: .search) { submitted = text.trimmingCharacters(in: .whitespaces) }
        .onChange(of: text) { if $0.isEmpty { submitted = "" } }
        .task(id: submitted) { history = (try? await Api.searchHistory()) ?? [] }
    }
}

// ───────────────────────── Закладки ─────────────────────────

struct BookmarksView: View {
    @EnvironmentObject var app: AppState
    @State private var sel = 1
    private let tabs: [(Int, String)] = [
        (1, "Смотрю"), (2, "В планах"), (3, "Просмотрено"), (4, "Отложено"), (5, "Брошено"), (6, "Избранное"), (7, "История"),
    ]

    var body: some View {
        Group {
            if !app.authorized {
                VStack(spacing: 8) {
                    Image(systemName: "bookmark").font(.largeTitle).foregroundStyle(.secondary)
                    Text("Войдите в аккаунт Anixart на вкладке «Профиль», чтобы увидеть списки, избранное и историю")
                        .multilineTextAlignment(.center).foregroundStyle(.secondary)
                }.padding(32)
            } else {
                VStack(spacing: 0) {
                    ScrollView(.horizontal, showsIndicators: false) {
                        HStack {
                            ForEach(tabs, id: \.0) { id, label in
                                Button(label) { sel = id }
                                    .buttonStyle(.bordered)
                                    .tint(sel == id ? .accentColor : .gray)
                            }
                        }.padding(12)
                    }
                    PagedGrid { page in
                        switch sel {
                        case 1...5: return try await Api.myList(sel, page: page)
                        case 6: return try await Api.favorites(page: page)
                        default: return try await Api.history(page: page)
                        }
                    }.id(sel)
                }
            }
        }
        .navigationTitle("Закладки")
    }
}

// ───────────────────────── Лента ─────────────────────────

struct FeedView: View {
    @EnvironmentObject var app: AppState
    @State private var latest: Bool?

    var body: some View {
        let isLatest = latest ?? !app.authorized
        VStack(spacing: 0) {
            Picker("", selection: Binding(get: { isLatest }, set: { latest = $0 })) {
                Text("Подписки").tag(false)
                Text("Свежее").tag(true)
            }
            .pickerStyle(.segmented).padding(12)
            FeedList(latest: isLatest).id(isLatest)
        }
        .navigationTitle("Лента")
    }
}

struct FeedList: View {
    let latest: Bool
    @StateObject private var paged: Paged<Article>

    init(latest: Bool) {
        self.latest = latest
        _paged = StateObject(wrappedValue: Paged { try await Api.feed(page: $0, latest: latest) })
    }

    var body: some View {
        ScrollView {
            LazyVStack(spacing: 12) {
                ForEach(Array(paged.items.enumerated()), id: \.offset) { _, a in
                    NavigationLink(value: Route.article(a.id)) { ArticleCard(a: a) }.buttonStyle(.plain)
                }
                PagedFooter(paged: paged)
            }.padding(.horizontal, 12)
        }
    }
}

struct ArticleCard: View {
    let a: Article
    var body: some View {
        VStack(alignment: .leading, spacing: 0) {
            if let img = a.firstImage, !img.isEmpty {
                Poster(url: img).aspectRatio(16.0 / 9.0, contentMode: .fit)
            }
            VStack(alignment: .leading, spacing: 6) {
                let who = [a.channel?.title, a.author?.login].compactMap { $0 }.filter { !$0.isEmpty }.joined(separator: " · ")
                if !who.isEmpty { Text(who).font(.caption).foregroundStyle(.tint) }
                Text(a.preview).font(.subheadline).lineLimit(6).multilineTextAlignment(.leading)
                Text("▲ \(a.voteCount)   💬 \(a.commentCount)").font(.caption).foregroundStyle(.secondary)
            }.padding(12).frame(maxWidth: .infinity, alignment: .leading)
        }
        .background(Color(.secondarySystemBackground))
        .clipShape(RoundedRectangle(cornerRadius: 14))
    }
}

struct ArticleView: View {
    let id: Int64
    var body: some View {
        Loadable(id: "article-\(id)", load: { try await Api.article(id) }) { a in
            ScrollView {
                LazyVStack(alignment: .leading, spacing: 12) {
                    ForEach(Array(a.blocks.enumerated()), id: \.offset) { _, b in block(b) }
                }.padding(16)
            }
        }
        .navigationTitle("Статья")
        .navigationBarTitleDisplayMode(.inline)
    }

    @ViewBuilder
    private func block(_ b: Block) -> some View {
        switch b.type {
        case "header":
            Text(b.text ?? "").font((b.level ?? 2) <= 2 ? Font.title2.bold() : Font.headline)
        case "quote":
            VStack(alignment: .leading) {
                Text(b.text ?? "").italic()
                if let c = b.caption, !c.isEmpty { Text("— \(c)").font(.caption).foregroundStyle(.secondary) }
            }
            .padding(.leading, 12)
            .overlay(alignment: .leading) { Rectangle().fill(Color.accentColor).frame(width: 3) }
        case "list":
            VStack(alignment: .leading, spacing: 4) {
                ForEach(Array((b.items ?? []).enumerated()), id: \.offset) { i, t in
                    Text((b.ordered ?? false ? "\(i + 1). " : "• ") + t)
                }
            }
        case "media":
            ForEach(Array((b.urls ?? []).enumerated()), id: \.offset) { _, u in
                Poster(url: u, thumb: false).aspectRatio(16.0 / 9.0, contentMode: .fit)
                    .clipShape(RoundedRectangle(cornerRadius: 10))
            }
        case "embed":
            if let u = b.url, let url = URL(string: u) { Link((b.title ?? "").isEmpty ? u : (b.title ?? u), destination: url) }
        case "delimiter":
            Divider()
        default:
            Text(b.text ?? "")
        }
    }
}

// ───────────────────────── Профиль и вход ─────────────────────────

struct ProfileView: View {
    @EnvironmentObject var app: AppState
    let userId: Int64?

    var body: some View {
        Group {
            if userId == nil && !app.authorized {
                LoginView()
            } else {
                let pid = userId ?? app.session.profileId
                Loadable(id: "profile-\(pid)", load: { try await Api.profile(pid) }) { p in
                    ScrollView {
                        VStack(alignment: .leading, spacing: 16) {
                            HStack(spacing: 16) {
                                Poster(url: p.avatar).frame(width: 84, height: 84).clipShape(Circle())
                                VStack(alignment: .leading) {
                                    Text(p.login).font(.title2.bold())
                                    if !p.status.isEmpty { Text(p.status).foregroundStyle(.secondary).lineLimit(3) }
                                }
                            }
                            let stats: [(String, Int)] = [
                                ("Смотрю", p.watchingCount), ("В планах", p.planCount), ("Просмотрено", p.completedCount),
                                ("Отложено", p.holdOnCount), ("Брошено", p.droppedCount), ("Друзья", p.friendCount),
                            ]
                            LazyVGrid(columns: Array(repeating: GridItem(.flexible(), spacing: 8), count: 3), spacing: 8) {
                                ForEach(stats, id: \.0) { label, n in
                                    VStack {
                                        Text("\(n)").font(.title3.bold())
                                        Text(label).font(.caption).foregroundStyle(.secondary).lineLimit(1)
                                    }
                                    .frame(maxWidth: .infinity).padding(.vertical, 12)
                                    .background(Color(.secondarySystemBackground), in: RoundedRectangle(cornerRadius: 12))
                                }
                            }
                            Text("Просмотрено серий: \(p.watchedEpisodeCount) · Время: \(p.watchedTime / 3600) ч · Комментариев: \(p.commentCount)")
                                .font(.footnote).foregroundStyle(.secondary)
                            if userId == nil {
                                Button("Выйти", role: .destructive) {
                                    Task { try? await Api.signOut(); if let s = try? await Api.session() { app.session = s } }
                                }.buttonStyle(.bordered)
                            }
                        }.padding(16)
                    }
                }
            }
        }
        .navigationTitle(userId == nil ? "Профиль" : "")
        .toolbar {
            if userId == nil {
                ToolbarItem(placement: .navigationBarTrailing) {
                    NavigationLink(value: Route.settings) { Image(systemName: "gearshape") }
                }
            }
        }
    }
}

struct LoginView: View {
    @EnvironmentObject var app: AppState
    @State private var login = ""
    @State private var password = ""
    @State private var busy = false
    @State private var error: String?
    @State private var saved: [String] = []

    var body: some View {
        Form {
            Section {
                Text("Вход в аккаунт Anixart").font(.headline)
                Text("Без входа доступны каталог, поиск и просмотр.").font(.footnote).foregroundStyle(.secondary)
            }
            if !saved.isEmpty {
                Section("Сохранённые аккаунты") {
                    ForEach(saved, id: \.self) { name in
                        Button(name) { submit { try await Api.signInSaved(name) } }.disabled(busy)
                    }
                }
            }
            Section {
                TextField("Логин или e-mail", text: $login)
                    .textContentType(.username).textInputAutocapitalization(.never).autocorrectionDisabled()
                SecureField("Пароль", text: $password).textContentType(.password)
            }
            if let error { Section { Text(error).foregroundStyle(.red).font(.footnote) } }
            Section {
                Button(busy ? "Входим…" : "Войти") { submit { try await Api.signIn(login, password) } }
                    .disabled(busy || login.isEmpty || password.isEmpty)
            }
        }
        .task { saved = (try? await Api.savedAccounts()) ?? [] }
    }

    private func submit(_ block: @escaping () async throws -> SessionInfo) {
        busy = true; error = nil
        Task {
            do { app.session = try await block() } catch { self.error = humanMessage(error) }
            busy = false
        }
    }
}

// ───────────────────────── Настройки ─────────────────────────

struct SettingsView: View {
    @EnvironmentObject var app: AppState
    @State private var version = ""
    @State private var freed: String?

    private let accents: [Int64] = [0xFF8A1F, 0xE53935, 0xEC407A, 0x8E24AA, 0x3F51B5, 0x039BE5, 0x00ACC1, 0x43A047]
    private let players = [("Vlc", "VLC"), ("Outplayer", "Outplayer"), ("NPlayer", "nPlayer"), ("System", "Системный"), ("CopyLink", "Скопировать ссылку")]
    private let qualities = ["1080", "720", "480", "360", "auto"]

    var body: some View {
        let s = app.settings
        Form {
            Section("Оформление") {
                Picker("Тема", selection: Binding(get: { s.theme }, set: { v in Task { await app.set("theme", "\"\(v)\"") } })) {
                    Text("Тёмная").tag("Dark")
                    Text("Светлая").tag("Light")
                }.pickerStyle(.segmented)
                ScrollView(.horizontal, showsIndicators: false) {
                    HStack(spacing: 12) {
                        ForEach(accents, id: \.self) { c in
                            Circle()
                                .fill(Color(red: Double((c >> 16) & 0xFF) / 255, green: Double((c >> 8) & 0xFF) / 255, blue: Double(c & 0xFF) / 255))
                                .frame(width: 34, height: 34)
                                .overlay(Circle().stroke(Color.primary, lineWidth: s.accent == c ? 3 : 0))
                                .onTapGesture { Task { await app.set("accent", "\(c)") } }
                        }
                    }.padding(.vertical, 4)
                }
            }
            Section("Видеоплеер") {
                Picker("Плеер", selection: Binding(get: { s.player }, set: { v in Task { await app.set("player", "\"\(v)\"") } })) {
                    ForEach(players, id: \.0) { Text($0.1).tag($0.0) }
                }
                Picker("Качество", selection: Binding(get: { s.preferredQuality }, set: { v in Task { await app.set("preferred_quality", "\"\(v)\"") } })) {
                    ForEach(qualities, id: \.self) { Text($0 == "auto" ? "Авто" : "\($0)p").tag($0) }
                }
            }
            Section("Поведение") {
                toggle("Отмечать серии просмотренными", s.markWatched, "mark_watched")
                toggle("Запоминать озвучку и источник", s.rememberSource, "remember_source")
                toggle("Запоминать логин и пароль", s.rememberPassword, "remember_password")
            }
            Section("Сеть") {
                toggle("Альтернативное подключение к API", s.alternativeConnection, "alternative_connection")
                toggle("Прокси для обложек", s.imageProxyEnabled, "image_proxy_enabled")
                Button("Очистить кэш изображений") {
                    Task {
                        let n = await Api.clearImageCache()
                        ImageStore.cache.removeAllObjects()
                        freed = "Освобождено: \(n / 1024 / 1024) МБ"
                    }
                }
                if let freed { Text(freed).font(.footnote).foregroundStyle(.secondary) }
            }
            Section { Text("AniLot \(version) · неофициальный клиент Anixart").font(.footnote).foregroundStyle(.secondary) }
        }
        .navigationTitle("Настройки")
        .navigationBarTitleDisplayMode(.inline)
        .task { version = await Api.version() }
    }

    private func toggle(_ title: String, _ value: Bool, _ key: String) -> some View {
        Toggle(title, isOn: Binding(get: { value }, set: { v in Task { await app.set(key, "\(v)") } }))
    }
}
