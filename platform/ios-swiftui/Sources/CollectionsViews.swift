import SwiftUI

// Вкладка «Коллекции» — перенос `crates/anilot-app/src/collections.rs`:
// общий список с сортировкой и поиском, «Мои» и «Избранные», страница коллекции, создание и редактирование.

private let collectionSorts: [(Int, String)] = [(1, "Популярные"), (2, "За год"), (3, "За сезон"), (4, "За неделю"), (5, "Новые"), (6, "Случайные")]

private extension UserCollection {
    var meta: String { "\(releaseCount) аниме · ♥ \(favoritesCount) · 💬 \(commentCount)" + (isPrivate ? " · 🔒 приватная" : "") }
}

// ───────────────────────── Карточка ─────────────────────────

/// Карточка коллекции в списке: обложка, название, автор, описание и счётчики.
struct CollectionCard: View {
    let collection: UserCollection
    @Environment(\.pal) private var pal

    var body: some View {
        NavigationLink(value: Route.collection(collection.id)) {
            HStack(spacing: 12) {
                Poster(url: collection.cover ?? collection.image)
                    .frame(width: 120, height: 68)
                    .clipShape(RoundedRectangle(cornerRadius: 10))
                VStack(alignment: .leading, spacing: 3) {
                    Text(collection.title).font(.subheadline.weight(.bold)).foregroundStyle(pal.text).lineLimit(2)
                    if let login = collection.creator?.login, !login.isEmpty {
                        Text("Автор: \(login)").font(.caption).foregroundStyle(pal.muted).lineLimit(1)
                    }
                    let description = collection.description.trimmingCharacters(in: .whitespacesAndNewlines)
                    if !description.isEmpty { Text(description).font(.caption).foregroundStyle(pal.muted).lineLimit(2) }
                    Text(collection.meta).font(.caption).foregroundStyle(pal.muted)
                }
                .multilineTextAlignment(.leading)
                .frame(maxWidth: .infinity, alignment: .leading)
            }
            .padding(12).aniCard()
        }
        .buttonStyle(.plain)
    }
}

// ───────────────────────── Список ─────────────────────────

private enum CollectionsSection: String, CaseIterable {
    case all = "Все", mine = "Мои", favorites = "Избранные"
}

struct CollectionsHubView: View {
    @EnvironmentObject var app: AppState
    @Environment(\.pal) private var pal
    @Environment(\.pushRoute) private var pushRoute
    @State private var section = CollectionsSection.all
    @State private var sort = 1
    /// Текст в поле поиска и отправленный запрос.
    @State private var input = ""
    @State private var query = ""

    var body: some View {
        ScrollView {
            VStack(alignment: .leading, spacing: 10) {
                Picker("Раздел", selection: $section) {
                    ForEach(CollectionsSection.allCases, id: \.self) { Text($0.rawValue).tag($0) }
                }
                .pickerStyle(.segmented)
                Button {
                    if app.authorized { pushRoute(.collectionEditor(0)) }
                    else { app.notice = "Войдите в аккаунт, чтобы создавать коллекции" }
                } label: { Text("＋ Создать").frame(maxWidth: .infinity) }
                .buttonStyle(AniButtonStyle())
                if section == .all {
                    HStack(spacing: 8) {
                        TextField("Поиск коллекций", text: $input)
                            .textFieldStyle(.roundedBorder)
                            .submitLabel(.search)
                            .onSubmit(search)
                        Button("Найти", action: search).buttonStyle(AniButtonStyle(primary: false))
                    }
                    FlowLayout(spacing: 8) {
                        ForEach(collectionSorts, id: \.0) { item in
                            Chip(title: item.1, selected: query.isEmpty && sort == item.0) {
                                sort = item.0; query = ""; input = ""
                            }
                        }
                    }
                } else if !app.authorized {
                    Text("Войдите в аккаунт, чтобы видеть свои и избранные коллекции").font(.footnote).foregroundStyle(pal.muted)
                }
                // Новый ключ — новый список с первой страницы; пока фильтры те же, страницы и прокрутка сохраняются.
                CollectionList(section: section, sort: sort, query: query, emptyText: emptyText)
                    .id("\(section.rawValue)|\(sort)|\(query)|\(app.authorized)|\(app.session.profileId)|\(app.collectionsVersion)")
            }
            .padding(12)
        }
        .refreshable { app.collectionsVersion += 1 }
        .aniScreen()
        .navigationTitle("Коллекции")
        .navigationBarTitleDisplayMode(.inline)
    }

    private var emptyText: String? {
        switch section {
        case .all: return "Коллекции не найдены"
        case .mine: return app.authorized ? "У вас пока нет коллекций — создайте первую" : nil
        case .favorites: return app.authorized ? "В избранном пока пусто" : nil
        }
    }

    private func search() {
        section = .all
        query = input.trimmingCharacters(in: .whitespacesAndNewlines)
    }
}

private struct CollectionList: View {
    let emptyText: String?
    @StateObject private var paged: Paged<UserCollection>
    @Environment(\.pal) private var pal

    init(section: CollectionsSection, sort: Int, query: String, emptyText: String?) {
        self.emptyText = emptyText
        _paged = StateObject(wrappedValue: Paged { page in
            switch section {
            case .mine: return try await Api.myCollections(page: page)
            case .favorites: return try await Api.favoriteCollections(page: page)
            case .all:
                if query.isEmpty { return try await Api.collections(sort: sort, page: page) }
                return try await Api.searchCollections(query, page: page)
            }
        })
    }

    var body: some View {
        CollectionRows(paged: paged, emptyText: emptyText)
    }
}

private struct CollectionRows: View {
    @ObservedObject var paged: Paged<UserCollection>
    let emptyText: String?
    @Environment(\.pal) private var pal

    /// Коллекция может повториться на соседней странице.
    private var unique: [UserCollection] {
        var seen = Set<Int64>()
        return paged.items.filter { seen.insert($0.id).inserted }
    }

    var body: some View {
        LazyVStack(spacing: 10) {
            ForEach(unique) { CollectionCard(collection: $0) }
            if let e = paged.error {
                Text(e).font(.footnote).foregroundStyle(.red)
                Button("Повторить") { paged.more() }
            } else if paged.hasNext {
                ProgressView().padding().id(paged.items.count).onAppear { paged.more() }
            } else if paged.items.isEmpty, let emptyText {
                Text(emptyText).foregroundStyle(pal.muted).multilineTextAlignment(.center).padding(32)
            }
        }
        .frame(maxWidth: .infinity)
    }
}

/// Коллекции пользователя (из профиля).
struct CollectionsView: View {
    let profileId: Int64
    @EnvironmentObject var app: AppState

    var body: some View {
        ScrollView {
            ProfileCollectionList(profileId: profileId)
                .id(app.collectionsVersion)
                .padding(12)
        }
        .aniScreen()
        .navigationTitle("Коллекции")
        .navigationBarTitleDisplayMode(.inline)
    }
}

private struct ProfileCollectionList: View {
    @StateObject private var paged: Paged<UserCollection>

    init(profileId: Int64) {
        _paged = StateObject(wrappedValue: Paged { try await Api.profileCollections(profileId, page: $0) })
    }

    var body: some View { CollectionRows(paged: paged, emptyText: "Коллекций пока нет") }
}

// ───────────────────────── Страница коллекции ─────────────────────────

struct CollectionDetailView: View {
    let id: Int64
    @EnvironmentObject var app: AppState
    @Environment(\.pal) private var pal
    @Environment(\.pushRoute) private var pushRoute
    @Environment(\.dismiss) private var dismiss
    @StateObject private var releases: Paged<Release>
    @State private var detail: UserCollection?
    @State private var error: String?
    @State private var preview: [Comment] = []
    @State private var confirmDelete = false
    @State private var busy = false
    @State private var seenVersion: Int?

    init(id: Int64) {
        self.id = id
        _releases = StateObject(wrappedValue: Paged { try await Api.collectionReleases(id, page: $0) })
    }

    var body: some View {
        ScrollView {
            if let c = detail {
                VStack(alignment: .leading, spacing: 12) {
                    header(c)
                    Text("Аниме в коллекции").font(.subheadline.weight(.semibold)).foregroundStyle(pal.accent)
                    releaseGrid
                    Text("Комментарии (\(c.commentCount))").font(.subheadline.weight(.semibold)).foregroundStyle(pal.accent)
                    ForEach(preview) { comment in CommentRow(comment: comment).padding(12).aniCard() }
                    NavigationLink(value: Route.collectionComments(id)) {
                        Text(c.commentCount > 0 ? "Все комментарии (\(c.commentCount))" : "Написать комментарий")
                            .frame(maxWidth: .infinity)
                    }
                    .buttonStyle(AniButtonStyle(primary: c.commentCount == 0))
                }
                .padding(12)
            } else if let error {
                VStack(spacing: 8) {
                    Text(error).font(.footnote).foregroundStyle(.red).multilineTextAlignment(.center)
                    Button("Повторить") { Task { await load() } }
                }
                .frame(maxWidth: .infinity).padding(32)
            } else {
                ProgressView().frame(maxWidth: .infinity).padding(32)
            }
        }
        .aniScreen()
        .navigationTitle("Коллекция")
        .navigationBarTitleDisplayMode(.inline)
        // Свежие счётчики и комментарии при каждом показе, релизы — только после правки коллекции.
        .task { await load() }
        .onAppear {
            if seenVersion == nil { releases.more() }
            else if seenVersion != app.collectionsVersion { releases.reload() }
            seenVersion = app.collectionsVersion
        }
        .alert("Удалить коллекцию?", isPresented: $confirmDelete) {
            Button("Да, удалить", role: .destructive) { Task { await delete() } }
            Button("Отмена", role: .cancel) {}
        }
    }

    private func header(_ c: UserCollection) -> some View {
        VStack(alignment: .leading, spacing: 10) {
            Color.clear
                .aspectRatio(16.0 / 9.0, contentMode: .fit)
                .overlay { Poster(url: c.cover ?? c.image, thumb: false) }
                .clipShape(RoundedRectangle(cornerRadius: 12))
            Text(c.title).font(.title3.weight(.bold))
            if let author = c.creator, let aid = author.id, aid > 0 {
                NavigationLink(value: Route.user(aid)) {
                    HStack(spacing: 8) {
                        Poster(url: author.avatar ?? "").frame(width: 28, height: 28).clipShape(Circle())
                        Text(author.login ?? "").font(.subheadline.weight(.semibold)).foregroundStyle(pal.text)
                    }
                }
                .buttonStyle(.plain)
            }
            let description = c.description.trimmingCharacters(in: .whitespacesAndNewlines)
            if !description.isEmpty { Text(description).font(.subheadline) }
            Text(meta(c)).font(.caption).foregroundStyle(pal.muted)
            if c.isMine == true {
                HStack(spacing: 8) {
                    Button("✎ Редактировать") { pushRoute(.collectionEditor(id)) }.buttonStyle(AniButtonStyle(primary: false))
                    Button("🗑 Удалить") { confirmDelete = true }.buttonStyle(AniButtonStyle(primary: false))
                }
            } else {
                Chip(title: c.isFavorite == true ? "♥ В избранном" : "♡ В избранное", selected: c.isFavorite == true) {
                    Task { await toggleFavorite() }
                }
            }
        }
        .frame(maxWidth: .infinity, alignment: .leading)
        .padding(14).aniCard()
    }

    private func meta(_ c: UserCollection) -> String {
        let last = c.lastUpdateDate ?? 0
        let updated = agoText(last > 0 ? last : (c.creationDate ?? 0))
        return updated.isEmpty ? c.meta : c.meta + " · обновлена \(updated)"
    }

    @ViewBuilder
    private var releaseGrid: some View {
        LazyVGrid(columns: [GridItem(.adaptive(minimum: 108), spacing: 10)], spacing: 12) {
            ForEach(Array(releases.items.enumerated()), id: \.offset) { _, r in ReleaseCard(r: r) }
        }
        if let e = releases.error {
            Text(e).font(.footnote).foregroundStyle(.red)
            Button("Повторить") { releases.more() }
        } else if releases.loading {
            ProgressView().frame(maxWidth: .infinity)
        } else if releases.items.isEmpty {
            Text("В коллекции пока пусто").font(.footnote).foregroundStyle(pal.muted)
        } else if releases.hasNext {
            Button { releases.more() } label: { Text("Показать ещё").frame(maxWidth: .infinity) }
                .buttonStyle(AniButtonStyle(primary: false))
        }
    }

    private func load() async {
        error = nil
        do { detail = try await Api.collection(id) }
        catch { if detail == nil { self.error = humanMessage(error) } }
        if let page = try? await Api.collectionComments(id, page: 0) { preview = Array(page.items.prefix(3)) }
    }

    private func toggleFavorite() async {
        guard app.authorized else { app.notice = "Войдите в аккаунт"; return }
        guard !busy, let before = detail else { return }
        busy = true
        let add = !(before.isFavorite ?? false)
        detail?.isFavorite = add
        detail?.favoritesCount = max(0, before.favoritesCount + (add ? 1 : -1))
        do { try await Api.setCollectionFavorite(id, add) }
        catch {
            detail = before
            app.notice = humanMessage(error)
        }
        busy = false
    }

    private func delete() async {
        do {
            try await Api.deleteCollection(id)
            app.notice = "Коллекция удалена"
            app.collectionsVersion += 1
            dismiss()
        } catch { app.notice = humanMessage(error) }
    }
}

// ───────────────────────── Создание и редактирование ─────────────────────────

/// `id = 0` — новая коллекция.
@MainActor
private final class CollectionEditorModel: ObservableObject {
    let id: Int64
    @Published var title = ""
    @Published var description = ""
    @Published var isPrivate = false
    @Published var releases: [Release] = []
    /// Пока правимая коллекция не загружена целиком, сохранять нельзя: иначе затрётся список релизов.
    @Published var loaded: Bool
    @Published var loadError: String?
    @Published var query = ""
    @Published var results: [Release]?
    @Published var searching = false
    @Published var searchError: String?
    @Published var saving = false
    private var searchNumber = 0

    init(_ id: Int64) {
        self.id = id
        self.loaded = id == 0
    }

    func load() async {
        guard !loaded else { return }
        loadError = nil
        do {
            let c = try await Api.collection(id)
            let list = try await Api.myCollectionReleases(id)
            title = c.title
            description = c.description
            isPrivate = c.isPrivate
            releases = list
            loaded = true
        } catch { loadError = humanMessage(error) }
    }

    func search() {
        let q = query.trimmingCharacters(in: .whitespacesAndNewlines)
        guard !q.isEmpty else { return }
        searchNumber += 1
        let number = searchNumber
        searching = true
        searchError = nil
        results = nil
        Task {
            do {
                let found = try await Api.searchCollectionReleases(q).items
                if number == searchNumber { results = found; searching = false }
            } catch {
                if number == searchNumber { searchError = humanMessage(error); searching = false }
            }
        }
    }
}

struct CollectionEditorView: View {
    @StateObject private var model: CollectionEditorModel
    @EnvironmentObject var app: AppState
    @Environment(\.pal) private var pal
    @Environment(\.dismiss) private var dismiss
    @Environment(\.replaceRoute) private var replaceRoute

    init(id: Int64) {
        _model = StateObject(wrappedValue: CollectionEditorModel(id))
    }

    var body: some View {
        ScrollView {
            if model.loaded {
                form
            } else if let e = model.loadError {
                VStack(spacing: 8) {
                    Text(e).font(.footnote).foregroundStyle(.red).multilineTextAlignment(.center)
                    Button("Повторить") { Task { await model.load() } }
                }
                .frame(maxWidth: .infinity).padding(32)
            } else {
                ProgressView().frame(maxWidth: .infinity).padding(32)
            }
        }
        .aniScreen()
        .navigationTitle(model.id > 0 ? "Редактирование коллекции" : "Новая коллекция")
        .navigationBarTitleDisplayMode(.inline)
        .task { await model.load() }
    }

    private var form: some View {
        LazyVStack(alignment: .leading, spacing: 10) {
            fields
            selectedReleases
            releaseSearch
            saveButton
        }
        .padding(12)
    }

    private var fields: some View {
        VStack(alignment: .leading, spacing: 10) {
            TextField("Название коллекции", text: $model.title).textFieldStyle(.roundedBorder)
            TextField("Описание (необязательно)", text: $model.description, axis: .vertical)
                .lineLimit(2...6).textFieldStyle(.roundedBorder)
            Chip(title: model.isPrivate ? "🔒 Приватная" : "🌐 Публичная", selected: model.isPrivate) { model.isPrivate.toggle() }
            Text("Приватную коллекцию видите только вы").font(.caption).foregroundStyle(pal.muted)
        }
    }

    private var selectedReleases: some View {
        LazyVStack(alignment: .leading, spacing: 10) {
            section("Аниме в коллекции (\(model.releases.count))")
            if model.releases.isEmpty {
                Text("Пока ничего не добавлено — найдите аниме ниже").font(.footnote).foregroundStyle(pal.muted)
            }
            ForEach(model.releases) { r in
                line(r, action: "✕ Убрать") { model.releases.removeAll { $0.id == r.id } }
            }
        }
    }

    private var releaseSearch: some View {
        VStack(alignment: .leading, spacing: 10) {
            section("Добавить аниме")
            HStack(spacing: 8) {
                TextField("Найти аниме, чтобы добавить", text: $model.query)
                    .textFieldStyle(.roundedBorder)
                    .submitLabel(.search)
                    .onSubmit { model.search() }
                Button("Найти") { model.search() }.buttonStyle(AniButtonStyle(primary: false))
            }
            if model.searching { ProgressView().frame(maxWidth: .infinity) }
            if let e = model.searchError {
                Text(e).font(.footnote).foregroundStyle(.red)
                Button("Повторить") { model.search() }
            }
            if let results = model.results {
                if results.isEmpty { Text("Ничего не найдено").foregroundStyle(pal.muted) }
                ForEach(Array(results.prefix(20))) { r in
                    let added = model.releases.contains { $0.id == r.id }
                    line(r, action: added ? "✓ Добавлено" : "＋ Добавить", disabled: added) {
                        if !model.releases.contains(where: { $0.id == r.id }) { model.releases.append(r) }
                    }
                }
            }
        }
    }

    private var saveButton: some View {
        Button { Task { await save() } } label: {
            Text(model.saving ? "Сохранение…" : model.id > 0 ? "Сохранить" : "Создать коллекцию").frame(maxWidth: .infinity)
        }
        .buttonStyle(AniButtonStyle())
        .disabled(model.saving)
        .padding(.top, 8)
    }

    private func section(_ title: String) -> some View {
        Text(title).font(.subheadline.weight(.semibold)).foregroundStyle(pal.accent).padding(.top, 8)
    }

    /// Строка релиза (постер, название, год и жанры) с кнопкой справа.
    private func line(_ r: Release, action: String, disabled: Bool = false, perform: @escaping () -> Void) -> some View {
        HStack(spacing: 10) {
            Poster(url: r.image).frame(width: 44, height: 62).clipShape(RoundedRectangle(cornerRadius: 8))
            VStack(alignment: .leading, spacing: 2) {
                Text(r.title).font(.subheadline.weight(.semibold)).lineLimit(2)
                Text([r.year, r.genres].filter { !$0.isEmpty }.joined(separator: " · "))
                    .font(.caption2).foregroundStyle(pal.muted).lineLimit(1)
            }
            .frame(maxWidth: .infinity, alignment: .leading)
            Button(action, action: perform).font(.caption.weight(.semibold)).disabled(disabled)
        }
        .padding(10).aniCard()
    }

    private func save() async {
        guard !model.saving, model.loaded else { return }
        let title = model.title.trimmingCharacters(in: .whitespacesAndNewlines)
        guard !title.isEmpty else { app.notice = "Введите название коллекции"; return }
        guard !model.releases.isEmpty else { app.notice = "Добавьте в коллекцию хотя бы одно аниме"; return }
        model.saving = true
        do {
            let saved = try await Api.saveCollection(
                model.id, title: title,
                description: model.description.trimmingCharacters(in: .whitespacesAndNewlines),
                isPrivate: model.isPrivate, releaseIds: model.releases.map(\.id))
            app.notice = model.id > 0 ? "Коллекция сохранена" : "Коллекция создана"
            app.collectionsVersion += 1
            // Новая коллекция сразу открывается вместо редактора; после правки — назад на её страницу.
            if model.id == 0 && saved > 0 { replaceRoute(.collection(saved)) } else { dismiss() }
        } catch {
            app.notice = humanMessage(error)
            model.saving = false
        }
    }
}
