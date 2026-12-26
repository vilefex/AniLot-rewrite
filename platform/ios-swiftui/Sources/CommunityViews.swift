import SwiftUI

// Страница релиза «как в Anixart»: рейтинг, списки, комментарии с ответами, коллекции.

// ───────────────────────── Рейтинг ─────────────────────────

struct RatingBlock: View {
    let release: Release
    let myVote: Int
    let avatar: String
    let onVote: (Int) -> Void
    @Environment(\.pal) private var pal
    @EnvironmentObject var app: AppState

    /// Голоса за 1…5 с учётом только что поставленной оценки (сервер отдаёт цифры на момент загрузки).
    private var counts: [Int] {
        var c = [release.vote1Count ?? 0, release.vote2Count ?? 0, release.vote3Count ?? 0, release.vote4Count ?? 0, release.vote5Count ?? 0]
        if release.myVote != myVote {
            if (1...5).contains(release.myVote) { c[release.myVote - 1] = max(0, c[release.myVote - 1] - 1) }
            if (1...5).contains(myVote) { c[myVote - 1] += 1 }
        }
        return c
    }

    var body: some View {
        let c = counts
        let total: Int = c.reduce(0, +)
        let weighted: Int = c.enumerated().reduce(0) { (sum: Int, item) -> Int in sum + (item.offset + 1) * item.element }
        let grade: Double = (release.myVote == myVote || total == 0) ? release.grade : Double(weighted) / Double(total)
        VStack(spacing: 14) {
            HStack(spacing: 18) {
                VStack(spacing: 2) {
                    Text(grade > 0 ? String(format: "%.1f", grade) : "—").font(.system(size: 46, weight: .bold))
                    Text("\(total > 0 ? total : release.voteCount) голосов").font(.caption).foregroundStyle(pal.muted)
                }
                .frame(minWidth: 96)
                VStack(spacing: 5) {
                    ForEach([5, 4, 3, 2, 1], id: \.self) { star in
                        HStack(spacing: 8) {
                            Text("\(star)").font(.caption2).foregroundStyle(pal.muted).frame(width: 10)
                            ShareBar(share: total > 0 ? Double(c[star - 1]) / Double(total) : 0, color: pal.accent)
                        }
                    }
                }
            }
            Divider()
            HStack(spacing: 12) {
                Poster(url: avatar).frame(width: 40, height: 40).clipShape(Circle())
                Spacer()
                ForEach(1...5, id: \.self) { n in
                    Button { onVote(myVote == n ? 0 : n) } label: {
                        Image(systemName: n <= myVote ? "star.fill" : "star")
                            .font(.title2).foregroundStyle(n <= myVote ? pal.accent : pal.muted)
                    }
                    .buttonStyle(.plain)
                    .accessibilityLabel("Оценка \(n)")
                }
                Spacer()
            }
            if !app.authorized { Text("Войдите в аккаунт, чтобы поставить оценку").font(.caption).foregroundStyle(pal.muted) }
        }
        .padding(16).aniCard().padding(.horizontal, 16)
    }
}

private struct ShareBar: View {
    let share: Double
    let color: Color

    var body: some View {
        GeometryReader { geo in
            ZStack(alignment: .leading) {
                Capsule().fill(Color.gray.opacity(0.22))
                Capsule().fill(color).frame(width: geo.size.width * CGFloat(share))
            }
        }
        .frame(height: 7)
    }
}

// ───────────────────────── «В списках» ─────────────────────────

struct ListStatsBlock: View {
    let release: Release
    let status: Int
    @Environment(\.pal) private var pal

    var body: some View {
        let raw = [release.watchingCount, release.planCount, release.completedCount, release.holdOnCount, release.droppedCount].map { $0 ?? 0 }
        let names = ["Смотрю", "В планах", "Просмотрено", "Отложено", "Брошено"]
        let colors: [Color] = [.green, .purple, .blue, .yellow, .red]
        // Мой список мог измениться после загрузки страницы.
        let counts = raw.enumerated().map { i, n in
            max(0, n - (release.profileListStatus == i + 1 ? 1 : 0) + (status == i + 1 ? 1 : 0))
        }
        let total = max(1, counts.reduce(0, +))
        VStack(spacing: 12) {
            GeometryReader { geo in
                HStack(spacing: 0) {
                    ForEach(0..<5, id: \.self) { i in
                        colors[i].frame(width: geo.size.width * CGFloat(counts[i]) / CGFloat(total))
                    }
                    Spacer(minLength: 0)
                }
            }
            .frame(height: 12)
            .background(Color.gray.opacity(0.22))
            .clipShape(Capsule())
            ForEach(0..<5, id: \.self) { i in
                HStack(spacing: 10) {
                    Circle().fill(colors[i]).frame(width: 10, height: 10)
                    Text(names[i]).font(.subheadline)
                    Spacer()
                    Text("\(counts[i])").font(.subheadline.weight(.semibold))
                }
            }
        }
        .padding(16).aniCard().padding(.horizontal, 16)
    }
}

// ───────────────────────── Комментарии ─────────────────────────

struct CommentRow: View {
    let comment: Comment
    var onReply: (() -> Void)?
    var onVote: ((Int) -> Void)?
    @State private var revealed = false
    @Environment(\.pal) private var pal

    var body: some View {
        HStack(alignment: .top, spacing: 10) {
            if let pid = comment.profile?.id {
                NavigationLink(value: Route.user(pid)) { avatar }.buttonStyle(.plain)
            } else { avatar }
            VStack(alignment: .leading, spacing: 5) {
                HStack(spacing: 8) {
                    Text(comment.profile?.login ?? "").font(.subheadline.weight(.semibold))
                    if let t = comment.timestamp, t > 0 { Text(agoText(t)).font(.caption).foregroundStyle(pal.muted) }
                    if comment.isEdited == true { Text("изменён").font(.caption2).foregroundStyle(pal.muted) }
                }
                if comment.isDeleted {
                    Text("Комментарий удалён").font(.subheadline.italic()).foregroundStyle(pal.muted)
                } else if comment.isSpoiler && !revealed {
                    Button("Спойлер — нажмите, чтобы показать") { revealed = true }.font(.subheadline).buttonStyle(.plain).foregroundStyle(pal.accent)
                } else {
                    Text(comment.message).font(.subheadline).frame(maxWidth: .infinity, alignment: .leading)
                }
                if !comment.isDeleted && (onReply != nil || onVote != nil) {
                    HStack(spacing: 14) {
                        if let onReply { Button("Ответить", action: onReply).font(.caption.weight(.semibold)).foregroundStyle(pal.muted) }
                        Spacer()
                        if let onVote {
                            Button { onVote(1) } label: {
                                Image(systemName: comment.vote == 1 ? "hand.thumbsup.fill" : "hand.thumbsup")
                                    .foregroundStyle(comment.vote == 1 ? Color.green : pal.muted)
                            }
                            let score = comment.voteCount ?? 0
                            Text("\(score)").font(.caption.weight(.bold))
                                .foregroundStyle(score > 0 ? Color.green : score < 0 ? Color.red : pal.muted)
                            Button { onVote(2) } label: {
                                Image(systemName: comment.vote == 2 ? "hand.thumbsdown.fill" : "hand.thumbsdown")
                                    .foregroundStyle(comment.vote == 2 ? Color.red : pal.muted)
                            }
                        }
                    }
                    .buttonStyle(.borderless)
                }
            }
        }
    }

    private var avatar: some View {
        Poster(url: comment.profile?.avatar ?? "").frame(width: 38, height: 38).clipShape(Circle())
    }
}

private struct ReplyTarget {
    let parentId: Int64
    let profileId: Int64
    let login: String
}

@MainActor
private final class CommentsModel: ObservableObject {
    @Published var items: [Comment] = []
    @Published var replies: [Int64: [Comment]] = [:]
    @Published var hasNext = true
    @Published var loading = false
    @Published var error: String?
    private var page = 0
    let releaseId: Int64

    init(_ releaseId: Int64) { self.releaseId = releaseId }

    func more() async {
        guard !loading, hasNext else { return }
        loading = true; error = nil
        do {
            let p = try await Api.comments(releaseId, page: page)
            let known = Set(items.map(\.id))
            items += p.items.filter { !known.contains($0.id) }
            hasNext = p.hasNext
            page += 1
        } catch { self.error = humanMessage(error) }
        loading = false
    }

    func reload() async {
        items = []; page = 0; hasNext = true
        await more()
    }

    func loadReplies(_ id: Int64) async throws { replies[id] = try await Api.commentReplies(id) }

    /// Лайк / дизлайк: повторное нажатие снимает голос.
    func vote(_ comment: Comment, _ pressed: Int) async throws {
        try await Api.commentVote(comment.id, pressed)
        func weight(_ v: Int) -> Int { v == 1 ? 1 : v == 2 ? -1 : 0 }
        func apply(_ c: inout Comment) {
            guard c.id == comment.id else { return }
            let old = c.vote ?? 0
            let next = old == pressed ? 0 : pressed
            c.voteCount = (c.voteCount ?? 0) - weight(old) + weight(next)
            c.vote = next
        }
        for i in items.indices { apply(&items[i]) }
        for key in Array(replies.keys) {
            guard var list = replies[key] else { continue }
            for i in list.indices { apply(&list[i]) }
            replies[key] = list
        }
    }
}

struct CommentsView: View {
    let releaseId: Int64
    @StateObject private var model: CommentsModel
    @EnvironmentObject var app: AppState
    @Environment(\.pal) private var pal
    @State private var text = ""
    @State private var spoiler = false
    @State private var reply: ReplyTarget?
    @State private var sending = false
    @State private var alertText: String?
    @FocusState private var focused: Bool

    init(releaseId: Int64) {
        self.releaseId = releaseId
        _model = StateObject(wrappedValue: CommentsModel(releaseId))
    }

    var body: some View {
        ScrollView {
            LazyVStack(alignment: .leading, spacing: 10) {
                ForEach(model.items) { c in thread(c) }
                if let e = model.error {
                    Text(e).font(.footnote).foregroundStyle(.red)
                    Button("Повторить") { Task { await model.more() } }
                } else if model.hasNext {
                    ProgressView().frame(maxWidth: .infinity).id(model.items.count).onAppear { Task { await model.more() } }
                } else if model.items.isEmpty {
                    Text("Комментариев пока нет — будьте первым").foregroundStyle(pal.muted).frame(maxWidth: .infinity).padding(32)
                }
            }
            .padding(12)
        }
        .safeAreaInset(edge: .bottom) { composer }
        .aniScreen()
        .navigationTitle("Комментарии")
        .navigationBarTitleDisplayMode(.inline)
        .refreshable { model.replies = [:]; await model.reload() }
        .alert("Ошибка", isPresented: Binding(get: { alertText != nil }, set: { if !$0 { alertText = nil } })) {
            Button("OK", role: .cancel) {}
        } message: { Text(alertText ?? "") }
    }

    private func thread(_ c: Comment) -> some View {
        VStack(alignment: .leading, spacing: 10) {
            CommentRow(comment: c, onReply: { answer(c, parent: c.id) }, onVote: { vote(c, $0) })
            let count = max(c.replyCount ?? 0, model.replies[c.id]?.count ?? 0)
            if count > 0 {
                Button(model.replies[c.id] == nil ? "Показать ответы (\(count))" : "Скрыть ответы") {
                    if model.replies[c.id] != nil { model.replies[c.id] = nil }
                    else { run { try await model.loadReplies(c.id) } }
                }
                .font(.caption.weight(.semibold)).foregroundStyle(pal.accent).padding(.leading, 48)
            }
            if let list = model.replies[c.id] {
                VStack(alignment: .leading, spacing: 12) {
                    ForEach(list) { r in CommentRow(comment: r, onReply: { answer(r, parent: c.id) }, onVote: { vote(r, $0) }) }
                }
                .padding(.leading, 28)
            }
        }
        .padding(12).aniCard()
    }

    @ViewBuilder
    private var composer: some View {
        if app.authorized {
            VStack(alignment: .leading, spacing: 6) {
                if let reply {
                    HStack {
                        Text("Ответ пользователю \(reply.login)").font(.caption).foregroundStyle(pal.accent)
                        Spacer()
                        Button { self.reply = nil } label: { Image(systemName: "xmark.circle.fill") }.foregroundStyle(pal.muted)
                    }
                }
                Toggle("Спойлер", isOn: $spoiler).font(.caption).tint(pal.accent)
                HStack(alignment: .bottom, spacing: 8) {
                    TextField(reply == nil ? "Написать комментарий" : "Написать ответ", text: $text, axis: .vertical)
                        .lineLimit(1...5).textFieldStyle(.roundedBorder).focused($focused)
                    Button { send() } label: { Image(systemName: "paperplane.fill").font(.title3) }
                        .disabled(sending || text.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty)
                }
            }
            .padding(12).background(pal.surface)
        } else {
            Text("Войдите в аккаунт, чтобы писать комментарии и голосовать")
                .font(.caption).foregroundStyle(pal.muted).frame(maxWidth: .infinity).padding(12).background(pal.surface)
        }
    }

    private func answer(_ c: Comment, parent: Int64) {
        guard app.authorized else { alertText = "Войдите в аккаунт"; return }
        reply = ReplyTarget(parentId: parent, profileId: c.profile?.id ?? 0, login: c.profile?.login ?? "")
        focused = true
    }

    private func vote(_ c: Comment, _ v: Int) {
        guard app.authorized else { alertText = "Войдите в аккаунт"; return }
        run { try await model.vote(c, v) }
    }

    private func send() {
        let message = text.trimmingCharacters(in: .whitespacesAndNewlines)
        let target = reply
        sending = true
        Task {
            do {
                try await Api.replyComment(releaseId, message, spoiler: spoiler, parent: target?.parentId ?? 0, replyTo: target?.profileId ?? 0)
                text = ""; spoiler = false; reply = nil; focused = false
                if let target { try await model.loadReplies(target.parentId) } else { await model.reload() }
            } catch { alertText = humanMessage(error) }
            sending = false
        }
    }

    private func run(_ block: @escaping () async throws -> Void) {
        Task {
            do { try await block() } catch { alertText = humanMessage(error) }
        }
    }
}

/// Превью на странице релиза: несколько комментариев и переход на отдельную страницу.
struct CommentsPreview: View {
    let releaseId: Int64
    let count: Int
    @State private var items: [Comment] = []
    @Environment(\.pal) private var pal

    var body: some View {
        VStack(alignment: .leading, spacing: 12) {
            ForEach(items.prefix(3)) { CommentRow(comment: $0) }
            NavigationLink(value: Route.comments(releaseId)) {
                Label(count > 0 ? "Все комментарии (\(count))" : "Написать комментарий", systemImage: "bubble.left.and.bubble.right")
                    .frame(maxWidth: .infinity)
            }
            .buttonStyle(AniButtonStyle(primary: false))
        }
        .padding(14).aniCard().padding(.horizontal, 16)
        .task { items = (try? await Api.comments(releaseId, page: 0).items) ?? [] }
    }
}

// ───────────────────────── Мои комментарии и коллекции ─────────────────────────

struct UserCommentsView: View {
    let profileId: Int64
    @State private var kind = "release"

    var body: some View {
        VStack(spacing: 0) {
            Picker("Раздел", selection: $kind) {
                Text("К релизам").tag("release")
                Text("К коллекциям").tag("collection")
                Text("К записям").tag("article")
            }
            .pickerStyle(.segmented).padding(12)
            UserCommentsList(profileId: profileId, kind: kind).id(kind)
        }
        .aniScreen()
        .navigationTitle("Комментарии")
        .navigationBarTitleDisplayMode(.inline)
    }
}

private struct UserCommentsList: View {
    @StateObject private var paged: Paged<Comment>
    @Environment(\.pal) private var pal

    init(profileId: Int64, kind: String) {
        _paged = StateObject(wrappedValue: Paged { try await Api.profileComments(profileId, kind, page: $0) })
    }

    var body: some View {
        ScrollView {
            LazyVStack(spacing: 8) {
                ForEach(paged.items) { c in
                    VStack(alignment: .leading, spacing: 8) {
                        target(c)
                        CommentRow(comment: c)
                    }
                    .padding(12).aniCard()
                }
                PagedFooter(paged: paged)
            }
            .padding(12)
        }
    }

    @ViewBuilder
    private func target(_ c: Comment) -> some View {
        if let t = c.release {
            link(t.titleRu ?? "Релиз", Route.release(t.id))
        } else if let t = c.collection {
            link(t.title ?? "Коллекция", Route.collection(t.id))
        } else if let t = c.article {
            link("Открыть запись", Route.article(t.id))
        }
    }

    private func link(_ title: String, _ route: Route) -> some View {
        NavigationLink(value: route) {
            Text("\(title) ›").font(.subheadline.weight(.bold)).foregroundStyle(pal.accent).frame(maxWidth: .infinity, alignment: .leading)
        }
        .buttonStyle(.plain)
    }
}

struct CollectionsView: View {
    let profileId: Int64
    @StateObject private var paged: Paged<UserCollection>
    @Environment(\.pal) private var pal

    init(profileId: Int64) {
        self.profileId = profileId
        _paged = StateObject(wrappedValue: Paged { try await Api.profileCollections(profileId, page: $0) })
    }

    var body: some View {
        ScrollView {
            LazyVStack(spacing: 10) {
                ForEach(paged.items) { c in
                    NavigationLink(value: Route.collection(c.id)) {
                        VStack(alignment: .leading, spacing: 8) {
                            if !c.image.isEmpty { Poster(url: c.image).frame(height: 150).clipShape(RoundedRectangle(cornerRadius: 10)) }
                            Text(c.title).font(.headline).foregroundStyle(pal.text)
                            if !c.description.isEmpty { Text(c.description).font(.caption).foregroundStyle(pal.muted).lineLimit(2) }
                            Text("\(c.releaseCount) аниме · ♥ \(c.favoritesCount) · 💬 \(c.commentCount)\(c.isPrivate ? " · приватная" : "")")
                                .font(.caption).foregroundStyle(pal.muted)
                        }
                        .frame(maxWidth: .infinity, alignment: .leading).padding(12).aniCard()
                    }
                    .buttonStyle(.plain)
                }
                PagedFooter(paged: paged)
            }
            .padding(12)
        }
        .aniScreen()
        .navigationTitle("Коллекции")
        .navigationBarTitleDisplayMode(.inline)
    }
}
