import SwiftUI

// ───────────────────────── Главная ─────────────────────────

struct HomeView: View {
    @EnvironmentObject var app: AppState
    @Environment(\.pal) private var pal
    @Environment(\.pushRoute) private var pushRoute
    @State private var errorText: String?

    var body: some View {
        ScrollView {
            // Порядок блоков — как на главной desktop-версии.
            LazyVStack(alignment: .leading, spacing: 0) {
                InterestingRow()
                NavRow(icon: "square.stack", title: "Коллекции", subtitle: "Подборки аниме: все, мои и избранные", route: .collectionsHub)
                    .padding(.horizontal, 16).padding(.top, 8)
                if app.authorized {
                    row("Рекомендовано", key: "rec", more: nil) { try await Api.recommendations().items }
                } else {
                    HStack(spacing: 12) {
                        Text("Войдите в аккаунт Anixart, чтобы видеть персональные рекомендации").font(.footnote).foregroundStyle(pal.muted)
                        Spacer()
                        NavigationLink("Войти", value: Route.login).buttonStyle(AniButtonStyle())
                    }
                    .padding(14).aniCard().padding(.horizontal, 16).padding(.vertical, 8)
                }
                row("Онгоинги", key: "ongoing", more: Route.catalog("ongoing")) { try await Api.catalog("ongoing").items }
                row("Сегодня в эфире", key: "today", more: Route.schedule) { try await Api.schedule().first?.items ?? [] }
                row("Анонсы", key: "announced", more: Route.catalog("announced")) { try await Api.catalog("announced").items }
                row("Вышедшее", key: "finished", more: Route.catalog("finished")) { try await Api.catalog("finished").items }
                row("Популярное", key: "popular", more: Route.catalog("popular")) { try await Api.catalog("popular").items }
                row("Фильмы", key: "movies", more: Route.catalog("movies")) { try await Api.catalog("movies").items }
                row("OVA", key: "ova", more: Route.catalog("ova")) { try await Api.catalog("ova").items }
                row("Обсуждаемое", key: "discussing", more: nil) { try await Api.discussing().items }
                row("Сейчас смотрят", key: "watching", more: nil) { try await Api.watching().items }
            }
            .padding(.bottom, 16)
        }
        .aniScreen()
        .navigationTitle("AniLot")
        .toolbar {
            ToolbarItemGroup(placement: .navigationBarTrailing) {
                NavigationLink(value: Route.schedule) { Image(systemName: "calendar") }
                Button { Task { await random() } } label: { Image(systemName: "dice") }
            }
        }
        .alert("Ошибка", isPresented: Binding(get: { errorText != nil }, set: { if !$0 { errorText = nil } })) {
            Button("OK", role: .cancel) {}
        } message: { Text(errorText ?? "") }
    }

    @ViewBuilder
    private func row(_ title: String, key: String, more: Route?, load: @escaping () async throws -> [Release]) -> some View {
        HStack {
            SectionTitle(title)
            Spacer()
            if let more { NavigationLink(value: more) { Text("Все ›").font(.subheadline) }.padding(.trailing, 16).padding(.top, 8) }
        }
        Loadable(id: key, load: load) { ReleaseStrip(items: $0) }
            .frame(height: 230)
    }

    private func random() async {
        do { pushRoute(.release(try await Api.randomRelease().id)) } catch { errorText = humanMessage(error) }
    }
}

/// Баннеры «Интересное» (блок «Обзор» на главной).
struct InterestingRow: View {
    @Environment(\.pal) private var pal

    var body: some View {
        Loadable(id: "interesting", load: { try await Api.interesting() }) { list in
            if !list.isEmpty {
                VStack(alignment: .leading, spacing: 0) {
                    SectionTitle("Обзор")
                    ScrollView(.horizontal, showsIndicators: false) {
                        LazyHStack(spacing: 10) {
                            ForEach(Array(list.enumerated()), id: \.offset) { _, b in banner(b) }
                        }.padding(.horizontal, 16)
                    }
                }
            }
        }
        .frame(minHeight: 0)
    }

    @ViewBuilder
    private func banner(_ b: Interesting) -> some View {
        let card = Poster(url: b.image, thumb: false)
            .frame(width: 280, height: 158)
            .overlay(alignment: .bottomLeading) {
                VStack(alignment: .leading, spacing: 2) {
                    Text(b.title).font(.subheadline.weight(.semibold)).lineLimit(1)
                    if !b.description.isEmpty { Text(b.description).font(.caption).lineLimit(1).opacity(0.8) }
                }
                .foregroundStyle(.white).padding(10).frame(maxWidth: .infinity, alignment: .leading)
                .background(Color.black.opacity(0.72))
            }
            .clipShape(RoundedRectangle(cornerRadius: 16))
        if b.type == 1 {
            NavigationLink(value: Route.release(b.id)) { card }.buttonStyle(.plain)
        } else if b.type == 2, !b.action.isEmpty {
            Button { Players.openURL(b.action) } label: { card }.buttonStyle(.plain)
        } else {
            card
        }
    }
}

struct CatalogView: View {
    let kind: String
    private static let titles = [
        "ongoing": "Онгоинги", "announced": "Анонсы", "finished": "Вышедшее",
        "popular": "Популярное", "movies": "Фильмы", "ova": "OVA",
    ]

    var body: some View {
        PagedGrid { try await Api.catalog(kind, page: $0) }
            .aniScreen()
            .navigationTitle(Self.titles[kind] ?? "Каталог")
            .navigationBarTitleDisplayMode(.inline)
    }
}

// ───────────────────────── Лента, статьи, каналы ─────────────────────────

struct FeedView: View {
    @EnvironmentObject var app: AppState
    /// 0 — подписки, 1 — свежее, 2 — каналы
    @State private var mode: Int?

    var body: some View {
        let m = mode ?? (app.authorized ? 0 : 1)
        VStack(spacing: 0) {
            HStack(spacing: 8) {
                Chip(title: "Подписки", selected: m == 0) { mode = 0 }
                Chip(title: "Свежее", selected: m == 1) { mode = 1 }
                Chip(title: "Каналы", selected: m == 2) { mode = 2 }
                Spacer()
            }
            .padding(12)
            if m == 2 { ChannelsList().id("channels") } else { FeedList(latest: m == 1).id(m) }
        }
        .aniScreen()
        .navigationTitle("Лента")
    }
}

struct FeedList: View {
    let latest: Bool
    @StateObject private var paged: Paged<Article>
    @StateObject private var composer = ArticleComposer()

    init(latest: Bool) {
        self.latest = latest
        _paged = StateObject(wrappedValue: Paged { try await Api.feed(page: $0, latest: latest) })
    }

    var body: some View {
        ScrollView {
            LazyVStack(spacing: 12) {
                ForEach(Array(paged.items.enumerated()), id: \.offset) { _, a in
                    ArticleCard(a: a, composer: composer)
                }
                PagedFooter(paged: paged)
            }.padding(.horizontal, 12)
        }
        .scrollDismissesKeyboard(.interactively)
        .onArticleCommented { paged.countComment($0) }
        .articleComposerAlert(composer)
    }
}

private struct ChannelsList: View {
    @EnvironmentObject var app: AppState
    @State private var recommended: Bool?

    var body: some View {
        let rec = recommended ?? !app.authorized
        VStack(spacing: 0) {
            if app.authorized {
                HStack(spacing: 8) {
                    Chip(title: "Мои подписки", selected: !rec) { recommended = false }
                    Chip(title: "Рекомендуемые", selected: rec) { recommended = true }
                    Spacer()
                }.padding(.horizontal, 12).padding(.bottom, 8)
            }
            ChannelPages(recommended: rec).id(rec)
        }
    }
}

private struct ChannelPages: View {
    @Environment(\.pal) private var pal
    @StateObject private var paged: Paged<ChannelFull>

    init(recommended: Bool) {
        _paged = StateObject(wrappedValue: Paged { recommended ? try await Api.channelsRecommended(page: $0) : try await Api.channelsSubscribed(page: $0) })
    }

    var body: some View {
        ScrollView {
            LazyVStack(spacing: 8) {
                ForEach(Array(paged.items.enumerated()), id: \.offset) { _, c in
                    NavigationLink(value: Route.channel(c.id)) {
                        HStack(spacing: 12) {
                            Poster(url: c.avatar).frame(width: 48, height: 48).clipShape(Circle())
                            VStack(alignment: .leading, spacing: 2) {
                                Text(c.isVerified ? "\(c.title) ✔" : c.title).font(.body.weight(.semibold)).lineLimit(1).foregroundStyle(pal.text)
                                Text("\(c.subscriberCount) подписчиков · \(c.articleCount) статей").font(.caption).foregroundStyle(pal.muted)
                            }
                            Spacer()
                        }
                        .padding(12).aniCard()
                    }.buttonStyle(.plain)
                }
                PagedFooter(paged: paged)
            }.padding(.horizontal, 12)
        }
    }
}

struct ChannelView: View {
    let id: Int64
    var body: some View {
        Loadable(id: "channel-\(id)", load: { try await Api.channel(id) }) { ChannelBody(ch: $0) }
            .aniScreen()
            .navigationTitle("Канал")
            .navigationBarTitleDisplayMode(.inline)
    }
}

private struct ChannelBody: View {
    @EnvironmentObject var app: AppState
    @Environment(\.pal) private var pal
    let ch: ChannelFull
    @State private var subscribed: Bool
    @State private var busy = false
    @State private var errorText: String?
    @StateObject private var paged: Paged<Article>
    @StateObject private var composer = ArticleComposer()

    init(ch: ChannelFull) {
        self.ch = ch
        _subscribed = State(initialValue: ch.isSubscribed)
        let id = ch.id
        _paged = StateObject(wrappedValue: Paged { try await Api.channelArticles(id, page: $0) })
    }

    var body: some View {
        ScrollView {
            LazyVStack(spacing: 12) {
                VStack(alignment: .leading, spacing: 10) {
                    HStack(spacing: 12) {
                        Poster(url: ch.avatar).frame(width: 64, height: 64).clipShape(Circle())
                        VStack(alignment: .leading, spacing: 2) {
                            Text(ch.isVerified ? "\(ch.title) ✔" : ch.title).font(.title3.bold())
                            Text("\(ch.subscriberCount) подписчиков · \(ch.articleCount) статей").font(.caption).foregroundStyle(pal.muted)
                        }
                    }
                    if !ch.description.isEmpty { Text(ch.description).font(.subheadline) }
                    HStack(spacing: 8) {
                        Button(subscribed ? "Вы подписаны" : "Подписаться") { toggle() }
                            .buttonStyle(AniButtonStyle(primary: !subscribed)).disabled(busy)
                        if ch.blogProfileId > 0 {
                            NavigationLink("Профиль автора", value: Route.user(ch.blogProfileId)).buttonStyle(AniButtonStyle(primary: false))
                        }
                    }
                }
                .padding(14).frame(maxWidth: .infinity, alignment: .leading).aniCard()

                ForEach(Array(paged.items.enumerated()), id: \.offset) { _, a in
                    ArticleCard(a: a, composer: composer)
                }
                if paged.items.isEmpty && !paged.hasNext && paged.error == nil {
                    Text("В канале пока нет статей").foregroundStyle(pal.muted).padding(24)
                } else {
                    PagedFooter(paged: paged)
                }
            }.padding(12)
        }
        .scrollDismissesKeyboard(.interactively)
        .onArticleCommented { paged.countComment($0) }
        .articleComposerAlert(composer)
        .alert("Ошибка", isPresented: Binding(get: { errorText != nil }, set: { if !$0 { errorText = nil } })) {
            Button("OK", role: .cancel) {}
        } message: { Text(errorText ?? "") }
    }

    private func toggle() {
        guard app.authorized else { errorText = "Войдите в аккаунт на вкладке «Ещё» → «Профиль»"; return }
        busy = true
        Task {
            do { try await Api.channelSubscribe(ch.id, !subscribed); subscribed.toggle() } catch { errorText = humanMessage(error) }
            busy = false
        }
    }
}

/// Карточка поста: тап по содержимому открывает статью, «Комментировать» раскрывает форму под ней.
/// Кнопки вынесены из `NavigationLink` — внутри ссылки они не получали бы нажатия.
struct ArticleCard: View {
    @Environment(\.pal) private var pal
    let a: Article
    @ObservedObject var composer: ArticleComposer

    var body: some View {
        VStack(alignment: .leading, spacing: 0) {
            NavigationLink(value: Route.article(a.id)) {
                VStack(alignment: .leading, spacing: 0) {
                    if let img = a.firstImage, !img.isEmpty {
                        Poster(url: img).aspectRatio(16.0 / 9.0, contentMode: .fit)
                    }
                    VStack(alignment: .leading, spacing: 6) {
                        let who = [a.channel?.title, a.author?.login].compactMap { $0 }.filter { !$0.isEmpty }.joined(separator: " · ")
                        if !who.isEmpty { Text(who).font(.caption).foregroundStyle(pal.accent) }
                        Text(a.preview).font(.subheadline).lineLimit(6).multilineTextAlignment(.leading).foregroundStyle(pal.text)
                    }.padding([.horizontal, .top], 12).frame(maxWidth: .infinity, alignment: .leading)
                }
                .contentShape(Rectangle())
            }
            .buttonStyle(.plain)

            HStack(spacing: 16) {
                Text("▲ \(a.voteCount)").foregroundStyle(pal.muted)
                Button { composer.toggle(a.id) } label: {
                    Text("💬 \(a.commentCount) · Комментировать")
                        .foregroundStyle(composer.openId == a.id ? pal.accent : pal.muted)
                        .frame(minHeight: 44)
                        .contentShape(Rectangle())
                }
                .buttonStyle(.plain)
                Spacer()
            }
            .font(.caption)
            .padding(.horizontal, 12)

            if composer.openId == a.id {
                ArticleCommentForm(composer: composer, articleId: a.id).padding([.horizontal, .bottom], 12)
            }
        }
        .aniCard()
    }
}

struct ArticleView: View {
    let id: Int64
    var body: some View {
        Loadable(id: "article-\(id)", load: { try await Api.article(id) }) { ArticleBody(a: $0) }
            .aniScreen()
            .navigationTitle("Статья")
            .navigationBarTitleDisplayMode(.inline)
    }
}

private struct ArticleBody: View {
    @EnvironmentObject var app: AppState
    @Environment(\.pal) private var pal
    let a: Article
    @State private var vote: Int
    @State private var votes: Int
    @State private var errorText: String?
    @StateObject private var comments: Paged<Comment>
    @StateObject private var composer = ArticleComposer()
    /// Свои комментарии, отправленные пока открыт экран.
    @State private var sent = 0

    init(a: Article) {
        self.a = a
        _vote = State(initialValue: a.vote ?? 0)
        _votes = State(initialValue: a.voteCount)
        let id = a.id
        _comments = StateObject(wrappedValue: Paged { try await Api.articleComments(id, page: $0) })
    }

    var body: some View {
        ScrollView {
            LazyVStack(alignment: .leading, spacing: 12) {
                HStack(spacing: 8) {
                    if let c = a.channel, let cid = c.id, cid > 0 {
                        NavigationLink(value: Route.channel(cid)) { Text(c.title ?? "Канал").font(.caption) }.buttonStyle(AniButtonStyle(primary: false))
                    }
                    if let p = a.author, let pid = p.id, pid > 0 {
                        NavigationLink(value: Route.user(pid)) { Text(p.login ?? "Автор").font(.caption) }.buttonStyle(AniButtonStyle(primary: false))
                    }
                    if let t = a.creationDate, t > 0 { Text(agoText(t)).font(.caption).foregroundStyle(pal.muted) }
                }
                ForEach(Array(a.blocks.enumerated()), id: \.offset) { _, b in block(b) }

                HStack(spacing: 8) {
                    Chip(title: "▲ \(votes)", selected: vote == 1) { send(vote == 1 ? 0 : 1) }
                    Chip(title: "▼", selected: vote == 2) { send(vote == 2 ? 0 : 2) }
                }
                GroupTitle("Комментарии (\(a.commentCount + sent))")
                ArticleCommentForm(composer: composer, articleId: a.id, autoFocus: false)
                ForEach(Array(comments.items.enumerated()), id: \.offset) { _, c in
                    if !c.isDeleted {
                        VStack(alignment: .leading, spacing: 2) {
                            if let p = c.profile, let pid = p.id {
                                NavigationLink(value: Route.user(pid)) { Text(p.login ?? "").font(.footnote.weight(.semibold)).foregroundStyle(pal.accent) }
                            }
                            Text(c.isSpoiler ? "[спойлер] \(c.message)" : c.message).font(.subheadline)
                        }
                    }
                }
                if comments.hasNext || comments.error != nil { PagedFooter(paged: comments) }
                else if comments.items.isEmpty { Text("Комментариев пока нет").foregroundStyle(pal.muted) }
            }
            .padding(16)
        }
        .scrollDismissesKeyboard(.interactively)
        .onArticleCommented { id in
            guard id == a.id else { return }
            sent += 1
            comments.reload()
        }
        .articleComposerAlert(composer)
        .alert("Ошибка", isPresented: Binding(get: { errorText != nil }, set: { if !$0 { errorText = nil } })) {
            Button("OK", role: .cancel) {}
        } message: { Text(errorText ?? "") }
    }

    private func send(_ v: Int) {
        guard app.authorized else { errorText = "Войдите в аккаунт"; return }
        Task {
            do {
                try await Api.articleVote(a.id, v)
                if vote == 1 { votes -= 1 }
                if v == 1 { votes += 1 }
                vote = v
            } catch { errorText = humanMessage(error) }
        }
    }

    @ViewBuilder
    private func block(_ b: Block) -> some View {
        switch b.type {
        case "header":
            Text(b.text ?? "").font((b.level ?? 2) <= 2 ? .title3.bold() : .headline)
        case "quote":
            VStack(alignment: .leading, spacing: 2) {
                Text(b.text ?? "").italic()
                if let c = b.caption, !c.isEmpty { Text("— \(c)").font(.caption).foregroundStyle(pal.muted) }
            }.padding(.leading, 12)
        case "list":
            VStack(alignment: .leading, spacing: 2) {
                ForEach(Array((b.items ?? []).enumerated()), id: \.offset) { i, t in Text((b.ordered ?? false ? "\(i + 1). " : "• ") + t) }
            }
        case "media":
            VStack(spacing: 8) {
                ForEach(Array((b.urls ?? []).enumerated()), id: \.offset) { _, u in
                    Poster(url: u, thumb: false).aspectRatio(16.0 / 9.0, contentMode: .fit).clipShape(RoundedRectangle(cornerRadius: 10))
                }
            }
        case "embed":
            Button(b.title ?? b.url ?? "") { Players.openURL(b.url ?? "") }.foregroundStyle(pal.accent)
        case "delimiter":
            Divider()
        default:
            Text(b.text ?? "")
        }
    }
}

// ───────────────────────── Профиль ─────────────────────────

struct ProfileView: View {
    let userId: Int64?
    @EnvironmentObject var app: AppState

    var body: some View {
        Group {
            if userId == nil && !app.authorized {
                LoginView()
            } else {
                let pid = userId ?? app.session.profileId
                Loadable(id: "profile-\(pid)", load: { try await Api.profile(pid) }) { p in
                    ProfileBody(p: p, isMe: userId == nil || p.isMe == true)
                }
            }
        }
        .aniScreen()
        .navigationTitle(userId == nil ? "Профиль" : "")
        .navigationBarTitleDisplayMode(.inline)
    }
}

private struct ProfileBody: View {
    @EnvironmentObject var app: AppState
    @Environment(\.pal) private var pal
    let p: Profile
    let isMe: Bool
    @State private var friendStatus: Int?
    @State private var busy = false
    @State private var which = 1
    @State private var errorText: String?

    init(p: Profile, isMe: Bool) {
        self.p = p
        self.isMe = isMe
        _friendStatus = State(initialValue: p.friendStatus)
    }

    private let lists: [(Int, String)] = [(1, "Смотрю"), (2, "В планах"), (3, "Просмотрено"), (4, "Отложено"), (5, "Брошено"), (0, "Оценки")]

    var body: some View {
        ScrollView {
            LazyVStack(alignment: .leading, spacing: 12) {
                header
                stats
                socials
                if let h = p.history, !h.isEmpty {
                    GroupTitle("Недавно смотрел")
                    ReleaseStrip(items: h).padding(.horizontal, -16)
                }
                GroupTitle(isMe ? "Мои списки" : "Списки")
                ScrollView(.horizontal, showsIndicators: false) {
                    HStack(spacing: 8) {
                        ForEach(lists, id: \.0) { id, label in Chip(title: label, selected: which == id) { which = id } }
                    }
                }
                ProfileList(profileId: p.id, which: which).id(which)
            }
            .padding(16)
        }
        .alert("Ошибка", isPresented: Binding(get: { errorText != nil }, set: { if !$0 { errorText = nil } })) {
            Button("OK", role: .cancel) {}
        } message: { Text(errorText ?? "") }
    }

    private var header: some View {
        VStack(alignment: .leading, spacing: 10) {
            HStack(spacing: 16) {
                Poster(url: p.avatar).frame(width: 84, height: 84).clipShape(Circle())
                VStack(alignment: .leading, spacing: 2) {
                    Text(p.login).font(.title2.bold())
                    if !p.status.isEmpty { Text(p.status).font(.footnote).foregroundStyle(pal.muted).lineLimit(3) }
                    if p.isOnline == true { Text("в сети").font(.caption).foregroundStyle(pal.success) }
                    else if let t = p.lastActivityTime, t > 0 { Text("был(а) \(agoText(t))").font(.caption).foregroundStyle(pal.muted) }
                    if let r = p.registerDate, r > 0 { Text("На сайте с \(dateText(r))").font(.caption).foregroundStyle(pal.muted) }
                    if p.isBanned == true { Text("Аккаунт заблокирован").font(.caption).foregroundStyle(pal.danger) }
                }
            }
            ScrollView(.horizontal, showsIndicators: false) {
                HStack(spacing: 8) {
                    if isMe {
                        NavigationLink("Настройки", value: Route.settings).buttonStyle(AniButtonStyle(primary: false))
                    } else if p.isBlocked == true || p.isMeBlocked == true {
                        Text("Действия недоступны: один из вас заблокировал другого").font(.caption).foregroundStyle(pal.muted)
                    } else {
                        let (label, primary): (String, Bool) = {
                            switch friendStatus {
                            case 0: return ("Отменить заявку", false)
                            case 1: return ("Принять заявку", true)
                            case 2: return ("Убрать из друзей", false)
                            default: return ("Добавить в друзья", true)
                            }
                        }()
                        Button(busy ? "Подождите…" : label) { changeFriendship() }
                            .buttonStyle(AniButtonStyle(primary: primary)).disabled(busy)
                    }
                    NavigationLink("Друзья · \(p.friendCount)", value: Route.friends(p.id)).buttonStyle(AniButtonStyle(primary: false))
                }
            }
        }
        .padding(14).frame(maxWidth: .infinity, alignment: .leading).aniCard()
    }

    private var stats: some View {
        var items: [(String, String)] = [
            ("\(p.watchedEpisodeCount)", "серий просмотрено"),
            (watchTimeText(p.watchedTime), "время просмотра"),
            ("\(p.commentCount)", "комментариев"),
            ("\(p.collectionCount ?? 0)", "коллекций"),
        ]
        if let f = p.favoriteCount, f > 0 { items.append(("\(f)", "в избранном")) }
        return LazyVGrid(columns: [GridItem(.flexible(), spacing: 8), GridItem(.flexible(), spacing: 8)], spacing: 8) {
            ForEach(Array(items.enumerated()), id: \.offset) { _, item in
                if item.1 == "комментариев" {
                    NavigationLink(value: Route.userComments(p.id)) { statCard(item, link: true) }.buttonStyle(.plain)
                } else if item.1 == "коллекций" {
                    NavigationLink(value: Route.collections(p.id)) { statCard(item, link: true) }.buttonStyle(.plain)
                } else {
                    statCard(item, link: false)
                }
            }
        }
    }

    private func statCard(_ item: (String, String), link: Bool) -> some View {
        VStack(spacing: 2) {
            Text(item.0).font(.title3.bold())
            Text(link ? "\(item.1) ›" : item.1).font(.caption).foregroundStyle(link ? pal.accent : pal.muted).lineLimit(1)
        }
        .frame(maxWidth: .infinity).padding(12).aniCard()
    }

    @ViewBuilder
    private var socials: some View {
        let links: [(String, String)] = [
            ("VK", p.vkPage ?? ""), ("Telegram", p.tgPage ?? ""), ("Instagram", p.instPage ?? ""),
            ("TikTok", p.ttPage ?? ""), ("Discord", p.discordPage ?? ""),
        ].filter { !$0.1.isEmpty }
        if !links.isEmpty {
            ScrollView(.horizontal, showsIndicators: false) {
                HStack(spacing: 8) {
                    ForEach(links, id: \.0) { name, value in
                        Chip(title: name) { UIPasteboard.general.string = value; errorText = "Скопировано: \(value)" }
                    }
                }
            }
        }
    }

    private func changeFriendship() {
        guard app.authorized else { errorText = "Войдите в аккаунт"; return }
        busy = true
        let send = friendStatus == nil || friendStatus == 1
        Task {
            do { friendStatus = try await Api.friendRequest(p.id, send: send) } catch { errorText = humanMessage(error) }
            busy = false
        }
    }
}

private struct ProfileList: View {
    let profileId: Int64
    let which: Int
    @Environment(\.pal) private var pal
    @StateObject private var paged: Paged<Release>

    init(profileId: Int64, which: Int) {
        self.profileId = profileId
        self.which = which
        _paged = StateObject(wrappedValue: Paged { which == 0 ? try await Api.profileVotes(profileId, page: $0) : try await Api.profileList(profileId, which, page: $0) })
    }

    var body: some View {
        VStack {
            LazyVGrid(columns: [GridItem(.adaptive(minimum: 108), spacing: 10)], spacing: 12) {
                ForEach(Array(paged.items.enumerated()), id: \.offset) { _, r in ReleaseCard(r: r) }
            }
            if paged.items.isEmpty && !paged.hasNext && paged.error == nil {
                Text("Здесь пока пусто (или пользователь скрыл список)").foregroundStyle(pal.muted).padding(24)
            } else {
                PagedFooter(paged: paged)
            }
        }
    }
}

// ───────────────────────── «Ещё» ─────────────────────────

/// Вкладка «Ещё»: профиль, загрузки и настройки (в нижней панели iPhone помещается пять вкладок).
struct MoreView: View {
    @EnvironmentObject var store: DownloadStore

    var body: some View {
        ScrollView {
            VStack(spacing: 8) {
                NavRow(icon: "person.crop.circle", title: "Профиль", subtitle: "Ваш профиль, друзья, списки", route: .profile)
                NavRow(icon: "arrow.down.circle", title: "Загрузки",
                       subtitle: store.jobs.contains(where: { $0.active }) ? "Идёт загрузка…" : "Скачанные серии и очередь", route: .downloads)
                NavRow(icon: "gearshape", title: "Настройки", subtitle: "Внешний вид, плеер, Shikimori, данные", route: .settings)
            }
            .padding(16)
        }
        .aniScreen()
        .navigationTitle("Ещё")
    }
}
