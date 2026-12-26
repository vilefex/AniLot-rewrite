import SwiftUI

/// Друзья с поиском: список фильтруется по мере набора, а кнопка «Найти» ищет по всем пользователям.
struct FriendsView: View {
    /// Предел автоматической догрузки списка друзей при поиске (как на desktop).
    private static let maxPages = 40

    let id: Int64
    @EnvironmentObject var app: AppState
    @Environment(\.pal) private var pal
    @StateObject private var paged: Paged<Profile>
    @State private var input = ""
    /// Запрос, отправленный в поиск по всем пользователям, и номер отправки (повторное «Найти» обновляет выдачу).
    @State private var submitted = ""
    @State private var attempt = 0
    @State private var errorText: String?
    @FocusState private var focused: Bool

    init(id: Int64) {
        self.id = id
        _paged = StateObject(wrappedValue: Paged { try await Api.friends(id, page: $0) })
    }

    private var query: String { input.trimmingCharacters(in: .whitespacesAndNewlines) }
    private var canLoadAll: Bool { paged.hasNext && paged.error == nil && paged.page < Self.maxPages }

    var body: some View {
        VStack(spacing: 0) {
            searchBar
            ScrollView {
                LazyVStack(alignment: .leading, spacing: 8) {
                    if query.isEmpty { allFriends } else { results }
                }
                .padding(12)
            }
            .scrollDismissesKeyboard(.immediately)
        }
        .aniScreen()
        .navigationTitle("Друзья")
        .navigationBarTitleDisplayMode(.inline)
        // Первая страница нужна и тогда, когда поиск начат до её загрузки.
        .onAppear { if paged.page == 0 { paged.more() } }
        // Фильтр должен видеть всех друзей, а не только загруженную страницу: догружаем остальные.
        .onChange(of: query) { _ in loadRest() }
        .onChange(of: paged.loading) { _ in loadRest() }
        .alert(errorText ?? "", isPresented: Binding(get: { errorText != nil }, set: { if !$0 { errorText = nil } })) {
            Button("OK", role: .cancel) {}
        }
    }

    private var searchBar: some View {
        HStack(spacing: 8) {
            HStack(spacing: 8) {
                Image(systemName: "magnifyingglass").foregroundStyle(pal.muted)
                TextField("Поиск друзей по нику", text: $input)
                    .focused($focused)
                    .textInputAutocapitalization(.never)
                    .autocorrectionDisabled()
                    .submitLabel(.search)
                    .onSubmit(search)
                if !input.isEmpty {
                    Button { input = "" } label: { Image(systemName: "xmark.circle.fill").foregroundStyle(pal.muted) }
                        .buttonStyle(.plain)
                        .accessibilityLabel("Очистить")
                }
            }
            .padding(.horizontal, 12)
            .frame(height: 44)
            .background(pal.surface2, in: RoundedRectangle(cornerRadius: 10))

            Button("Найти", action: search).buttonStyle(AniButtonStyle()).disabled(query.isEmpty)
        }
        .padding(.horizontal, 12)
        .padding(.top, 8)
    }

    @ViewBuilder
    private var allFriends: some View {
        ForEach(Array(paged.items.enumerated()), id: \.offset) { _, f in PersonRow(user: f) }
        if paged.items.isEmpty && !paged.hasNext && paged.error == nil {
            hint("Друзей пока нет")
        } else {
            PagedFooter(paged: paged)
        }
    }

    @ViewBuilder
    private var results: some View {
        let shown = paged.items.filter { $0.login.localizedCaseInsensitiveContains(query) }
        GroupTitle("В списке друзей")
        ForEach(Array(shown.enumerated()), id: \.offset) { _, f in PersonRow(user: f) }
        if let e = paged.error {
            VStack {
                Text(e).font(.footnote).foregroundStyle(pal.danger)
                Button("Повторить") { paged.more() }
            }.frame(maxWidth: .infinity)
        } else if canLoadAll {
            if shown.isEmpty { hint("Ищем среди друзей…") }
            ProgressView().frame(maxWidth: .infinity).padding()
        } else if shown.isEmpty {
            hint("Среди друзей никого не нашлось")
        }

        GroupTitle("Все пользователи")
        if submitted == query {
            PeopleResults(query: submitted).id("\(attempt)|\(submitted)")
        } else {
            hint("Нажмите «Найти», чтобы искать среди всех пользователей")
        }
    }

    private func hint(_ text: String) -> some View {
        Text(text).foregroundStyle(pal.muted).frame(maxWidth: .infinity, alignment: .leading).padding(12)
    }

    private func loadRest() {
        if !query.isEmpty && canLoadAll && !paged.loading { paged.more() }
    }

    private func search() {
        guard !query.isEmpty else { return }
        guard app.authorized else { errorText = "Войдите в аккаунт, чтобы искать пользователей"; return }
        focused = false
        submitted = query
        attempt += 1
    }
}

/// Поиск пользователей по нику среди всех.
private struct PeopleResults: View {
    @Environment(\.pal) private var pal
    @StateObject private var paged: Paged<Profile>

    init(query: String) {
        _paged = StateObject(wrappedValue: Paged { try await Api.searchProfiles(query, page: $0) })
    }

    var body: some View {
        LazyVStack(spacing: 8) {
            ForEach(Array(paged.items.enumerated()), id: \.offset) { _, u in PersonRow(user: u) }
            if paged.items.isEmpty && !paged.hasNext && paged.error == nil {
                Text("Пользователи не найдены").foregroundStyle(pal.muted).frame(maxWidth: .infinity, alignment: .leading).padding(12)
            } else {
                PagedFooter(paged: paged)
            }
        }
    }
}

/// Строка пользователя (список друзей и результаты поиска).
private struct PersonRow: View {
    @Environment(\.pal) private var pal
    let user: Profile

    var body: some View {
        NavigationLink(value: Route.user(user.id)) {
            HStack(spacing: 12) {
                Poster(url: user.avatar).frame(width: 44, height: 44).clipShape(Circle())
                VStack(alignment: .leading, spacing: 2) {
                    Text(user.login).font(.body.weight(.semibold)).foregroundStyle(pal.text)
                    if !user.status.isEmpty { Text(user.status).font(.caption).foregroundStyle(pal.muted).lineLimit(1) }
                }
                Spacer()
                if user.isOnline == true { Circle().fill(pal.success).frame(width: 8, height: 8) }
            }
            .padding(12).aniCard()
        }
        .buttonStyle(.plain)
    }
}
