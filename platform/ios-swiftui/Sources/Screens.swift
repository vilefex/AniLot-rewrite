import SwiftUI

// ───────────────────────── Главная ─────────────────────────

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
    /// Сколько аниме в каждой закладке.
    @State private var counts: [Int: Int] = [:]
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
                                Button(counts[id].map { "\(label) · \($0)" } ?? label) { sel = id }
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
        .task(id: "\(app.session.profileId)-\(sel)") { await loadCounts() }
        .navigationTitle("Закладки")
    }

    private func loadCounts() async {
        guard app.authorized else { counts = [:]; return }
        if let p = try? await Api.profile(app.session.profileId) {
            counts[1] = p.watchingCount; counts[2] = p.planCount; counts[3] = p.completedCount
            counts[4] = p.holdOnCount; counts[5] = p.droppedCount
        }
        if let f = try? await Api.favorites(page: 0) { counts[6] = Int(f.totalCount) }
        if let h = try? await Api.history(page: 0) { counts[7] = Int(h.totalCount) }
    }
}

// ───────────────────────── Лента ─────────────────────────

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
        .scrollContentBackground(.hidden)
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

