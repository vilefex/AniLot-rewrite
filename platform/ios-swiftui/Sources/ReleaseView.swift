import SwiftUI

@MainActor
final class EpisodesModel: ObservableObject {
    let releaseId: Int64
    @Published var dubbers: [Dubber] = []
    @Published var dubber: Dubber?
    @Published var sources: [Source] = []
    @Published var source: Source?
    @Published var episodes: [Episode] = []
    @Published var loading = true
    @Published var error: String?

    init(_ id: Int64) { releaseId = id }

    func start(remember: Bool) async {
        loading = true; error = nil
        do {
            dubbers = try await Api.dubbers(releaseId)
            let mem: RememberedSource? = remember ? (try? await Api.rememberedSource(releaseId)) ?? nil : nil
            dubber = dubbers.first { $0.id == mem?.typeId } ?? dubbers.first
            guard let d = dubber else { loading = false; return }
            try await loadSources(d, mem: mem, remember: remember)
        } catch {
            self.error = humanMessage(error); loading = false
        }
    }

    func select(dubber d: Dubber, remember: Bool) async {
        dubber = d
        loading = true; error = nil
        do { try await loadSources(d, mem: nil, remember: remember) }
        catch { self.error = humanMessage(error); loading = false }
    }

    func select(source s: Source, remember: Bool) async {
        source = s
        await loadEpisodes(remember: remember)
    }

    private func loadSources(_ d: Dubber, mem: RememberedSource?, remember: Bool) async throws {
        sources = try await Api.sources(releaseId, d.id)
        source = sources.first { $0.id == mem?.sourceId } ?? sources.first
        episodes = []
        if source == nil { loading = false; return }
        await loadEpisodes(remember: remember)
    }

    private func loadEpisodes(remember: Bool) async {
        guard let d = dubber, let s = source else { return }
        loading = true; error = nil
        do {
            episodes = try await Api.episodes(releaseId, d.id, s.id)
            if remember { try? await Api.rememberSource(releaseId, d, s) }
        } catch { self.error = humanMessage(error) }
        loading = false
    }
}

struct ReleaseView: View {
    let id: Int64
    var body: some View {
        Loadable(id: "release-\(id)", load: { try await Api.release(id) }) { ReleaseBody(r: $0) }
            .navigationBarTitleDisplayMode(.inline)
    }
}

private struct Chooser: Identifiable {
    let id = UUID()
    let media: ResolvedMedia
    let ep: Episode
    var markers: SkipMarkers?
}

private struct ReleaseBody: View {
    let r: Release
    @EnvironmentObject var app: AppState
    @StateObject private var model: EpisodesModel
    @State private var listStatus: Int
    @State private var favorite: Bool
    @State private var myVote: Int
    @State private var expanded = false
    @State private var showComments = false
    @State private var busyPos = -1
    @State private var chooser: Chooser?
    @State private var showVideos = false
    @EnvironmentObject var downloads: DownloadStore
    @State private var alertText: String?

    private let statuses: [(Int, String)] = [(0, "Не в списке"), (1, "Смотрю"), (2, "В планах"), (3, "Просмотрено"), (4, "Отложено"), (5, "Брошено")]

    init(r: Release) {
        self.r = r
        _model = StateObject(wrappedValue: EpisodesModel(r.id))
        _listStatus = State(initialValue: r.profileListStatus)
        _favorite = State(initialValue: r.isFavorite)
        _myVote = State(initialValue: r.myVote)
    }

    var body: some View {
        ScrollView {
            VStack(alignment: .leading, spacing: 0) {
                header
                actions
                if !r.description.isEmpty {
                    Text(r.description).font(.subheadline)
                        .lineLimit(expanded ? nil : 5)
                        .padding(16)
                        .onTapGesture { expanded.toggle() }
                }
                if !r.genres.isEmpty { Text(r.genres).font(.footnote).foregroundStyle(.tint).padding(.horizontal, 16) }

                SectionTitle("Серии")
                chips
                episodesList

                if !r.screenshotImages.isEmpty {
                    SectionTitle("Кадры")
                    ScrollView(.horizontal, showsIndicators: false) {
                        LazyHStack(spacing: 8) {
                            ForEach(Array(r.screenshotImages.enumerated()), id: \.offset) { _, u in
                                Poster(url: u).frame(width: 240, height: 135).clipShape(RoundedRectangle(cornerRadius: 10))
                            }
                        }.padding(.horizontal, 16)
                    }
                }

                Button(showVideos ? "Скрыть видео" : "Трейлеры и видео") { showVideos.toggle() }
                    .buttonStyle(AniButtonStyle(primary: false)).padding(.horizontal, 16).padding(.top, 8)
                if showVideos { VideosSection(releaseId: r.id) }

                Button(showComments ? "Скрыть комментарии" : "Комментарии (\(r.commentCount))") { showComments.toggle() }
                    .buttonStyle(AniButtonStyle(primary: false)).padding(16)
                if showComments { CommentsSection(releaseId: r.id) }

                if !r.relatedReleases.isEmpty { SectionTitle("Связанное"); ReleaseStrip(items: r.relatedReleases) }
                if !r.recommendedReleases.isEmpty { SectionTitle("Похожее"); ReleaseStrip(items: r.recommendedReleases) }
            }
            .padding(.bottom, 24)
        }
        .aniScreen()
        .task { await model.start(remember: app.settings.rememberSource) }
        .alert("Ошибка", isPresented: Binding(get: { alertText != nil }, set: { if !$0 { alertText = nil } })) {
            Button("OK", role: .cancel) {}
        } message: { Text(alertText ?? "") }
        .confirmationDialog("Качество", isPresented: Binding(get: { chooser != nil }, set: { if !$0 { chooser = nil } }), presenting: chooser) { c in
            ForEach(c.media.variants) { v in
                Button(v.label == "auto" ? "Авто" : "\(v.label)p") { start(c.media, v.url, c.ep) }
            }
            Button("Скопировать ссылку") { Players.launch(url: c.media.picked ?? c.media.variants.first?.url ?? "", player: "CopyLink") }
            Button("Отмена", role: .cancel) {}
        } message: { c in
            if let m = c.markers, !m.isEmpty { Text("\(c.media.provider)\nAniSkip: \(m.describe())") } else { Text(c.media.provider) }
        }
    }

    // ───── Секции ─────

    private var header: some View {
        HStack(alignment: .top, spacing: 14) {
            Poster(url: r.image, thumb: false)
                .frame(width: 120, height: 180)
                .clipShape(RoundedRectangle(cornerRadius: 12))
            VStack(alignment: .leading, spacing: 4) {
                Text(r.title).font(.title3.bold())
                if !r.titleOriginal.isEmpty { Text(r.titleOriginal).font(.footnote).foregroundStyle(.secondary) }
                let meta = [r.year, r.category?.name ?? "", r.status?.name ?? ""].filter { !$0.isEmpty }.joined(separator: " · ")
                if !meta.isEmpty { Text(meta).font(.footnote) }
                if !r.episodesText.isEmpty { Text(r.episodesText).font(.footnote) }
                if r.grade > 0 { Text(String(format: "★ %.2f  (%d)", r.grade, r.voteCount)).font(.footnote).foregroundStyle(.tint) }
                if !r.studio.isEmpty { Text(r.studio).font(.caption).foregroundStyle(.secondary) }
            }
        }.padding(16)
    }

    private var actions: some View {
        HStack(spacing: 12) {
            Menu {
                ForEach(statuses, id: \.0) { sid, label in
                    Button(label) { changeStatus(sid) }
                }
            } label: {
                Text(statuses.first { $0.0 == listStatus }?.1 ?? "Не в списке")
                    .padding(.horizontal, 12).padding(.vertical, 8)
                    .overlay(RoundedRectangle(cornerRadius: 10).stroke(Color.secondary.opacity(0.5)))
            }
            Button { toggleFavorite() } label: { Image(systemName: favorite ? "heart.fill" : "heart").font(.title3) }
            Menu {
                ForEach((1...5).reversed(), id: \.self) { n in
                    Button(String(repeating: "★", count: n)) { vote(n) }
                }
                if myVote > 0 { Button("Убрать оценку", role: .destructive) { vote(0) } }
            } label: { Image(systemName: myVote > 0 ? "star.fill" : "star").font(.title3) }
        }.padding(.horizontal, 16)
    }

    @ViewBuilder
    private var chips: some View {
        if model.dubbers.count > 1 {
            ScrollView(.horizontal, showsIndicators: false) {
                HStack {
                    ForEach(model.dubbers) { d in
                        Button(d.name) { Task { await model.select(dubber: d, remember: app.settings.rememberSource) } }
                            .buttonStyle(.bordered).tint(d.id == model.dubber?.id ? .accentColor : .gray)
                    }
                }.padding(.horizontal, 16)
            }
        }
        if model.sources.count > 1 {
            ScrollView(.horizontal, showsIndicators: false) {
                HStack {
                    ForEach(model.sources) { s in
                        Button(s.name) { Task { await model.select(source: s, remember: app.settings.rememberSource) } }
                            .buttonStyle(.bordered).tint(s.id == model.source?.id ? .accentColor : .gray)
                    }
                }.padding(16)
            }
        }
    }

    @ViewBuilder
    private var episodesList: some View {
        if model.loading {
            ProgressView().frame(maxWidth: .infinity).padding(24)
        } else if let e = model.error {
            VStack {
                Text(e).font(.footnote).foregroundStyle(.red)
                Button("Повторить") { Task { await model.start(remember: app.settings.rememberSource) } }
            }.frame(maxWidth: .infinity).padding()
        } else if model.episodes.isEmpty {
            Text("Серий нет").foregroundStyle(.secondary).padding(16)
        } else {
            LazyVStack(spacing: 0) {
                // У серий Anixart нет поля `id` (у всех он 0) — идентифицируем по номеру.
                ForEach(model.episodes, id: \.position) { ep in
                    HStack {
                        Text(ep.displayName).foregroundStyle(ep.isWatched ? .secondary : .primary)
                        Spacer()
                        if ep.isFiller { Text("филлер").font(.caption2).foregroundStyle(.secondary) }
                        if busyPos == ep.position { ProgressView() }
                        else if ep.isWatched { Text("✓").foregroundStyle(.tint) }
                        if let src = model.source { EpisodeDownloadButton(release: r, source: src, episode: ep) }
                    }
                    .padding(.horizontal, 16).padding(.vertical, 12)
                    .contentShape(Rectangle())
                    .onTapGesture { Task { await play(ep, choose: false) } }
                    .onLongPressGesture { Task { await play(ep, choose: true) } }
                    Divider().padding(.leading, 16)
                }
            }
            if app.authorized, let src = model.source {
                Button("Все серии просмотрены") {
                    Task {
                        do {
                            try await Api.markAllWatched(r.id, src.id)
                            for i in model.episodes.indices { model.episodes[i].isWatched = true }
                        } catch { alertText = humanMessage(error) }
                    }
                }
                .font(.footnote).padding(.horizontal, 16).padding(.top, 6)
            }
            Text("Нажмите — запустить, удерживайте — выбрать качество, ⬇ — скачать")
                .font(.caption2).foregroundStyle(.secondary).padding(.horizontal, 16).padding(.top, 6)
        }
    }

    // ───── Действия ─────

    private func requireAuth(_ block: () -> Void) {
        if app.authorized { block() } else { alertText = "Войдите в аккаунт на вкладке «Профиль»" }
    }

    private func changeStatus(_ new: Int) {
        requireAuth {
            let old = listStatus
            Task {
                do { try await Api.setListStatus(r.id, old: old, new: new); listStatus = new }
                catch { alertText = humanMessage(error) }
            }
        }
    }

    private func toggleFavorite() {
        requireAuth {
            let next = !favorite
            Task {
                do { try await Api.setFavorite(r.id, next); favorite = next }
                catch { alertText = humanMessage(error) }
            }
        }
    }

    private func vote(_ n: Int) {
        requireAuth {
            Task { if (try? await Api.vote(r.id, n)) != nil { myVote = n } }
        }
    }

    private func play(_ ep: Episode, choose: Bool) async {
        guard let s = model.source else { return }
        busyPos = ep.position
        defer { busyPos = -1 }
        do {
            // Метки AniSkip (из кэша ядра — работает и офлайн).
            let markers: SkipMarkers? = app.settings.aniskip ? await Api.aniskip(r.id, ep.position) : nil
            // Скачанная серия открывается без сети — через системное меню «Поделиться» (VLC, Outplayer, nPlayer…).
            if !choose, let local = await Api.downloadedPath(r.id, s.id, ep.position) {
                Players.openFile(path: local)
                markWatchedIfNeeded(ep)
                return
            }
            let target = try await Api.episodeTarget(r.id, s.id, ep.position)
            let media = try await Api.resolve(target.url.isEmpty ? ep.url : target.url)
            if choose || media.picked == nil {
                chooser = Chooser(media: media, ep: ep, markers: markers)
            } else if let url = media.picked {
                start(media, url, ep)
            }
        } catch {
            alertText = humanMessage(error)
        }
    }

    private func start(_ media: ResolvedMedia, _ url: String, _ ep: Episode) {
        Players.launch(url: url, player: app.settings.player) { alertText = $0 }
        markWatchedIfNeeded(ep)
    }

    private func markWatchedIfNeeded(_ ep: Episode) {
        guard let s = model.source, app.settings.markWatched, app.authorized else { return }
        Task {
            if (try? await Api.markWatched(r.id, s.id, ep.position)) != nil,
               let i = model.episodes.firstIndex(where: { $0.position == ep.position }) {
                model.episodes[i].isWatched = true
            }
        }
    }
}

private struct CommentsSection: View {
    let releaseId: Int64
    @EnvironmentObject var app: AppState
    @State private var items: [Comment] = []
    @State private var page = 0
    @State private var hasNext = true
    @State private var loading = false
    @State private var text = ""
    @State private var errorText: String?

    var body: some View {
        VStack(alignment: .leading, spacing: 10) {
            if app.authorized {
                HStack {
                    TextField("Ваш комментарий", text: $text).textFieldStyle(.roundedBorder)
                    Button("ОК") { send() }.buttonStyle(.borderedProminent)
                        .disabled(text.trimmingCharacters(in: .whitespaces).isEmpty)
                }
            }
            ForEach(items.filter { !$0.isDeleted }) { c in
                VStack(alignment: .leading, spacing: 2) {
                    if let pid = c.profile?.id {
                        NavigationLink(value: Route.user(pid)) {
                            Text(c.profile?.login ?? "").font(.footnote.weight(.semibold)).foregroundStyle(.tint)
                        }
                    } else {
                        Text(c.profile?.login ?? "").font(.footnote.weight(.semibold)).foregroundStyle(.tint)
                    }
                    Text(c.isSpoiler ? "[спойлер] \(c.message)" : c.message).font(.subheadline)
                }
            }
            if let errorText { Text(errorText).font(.footnote).foregroundStyle(.red) }
            if hasNext {
                Button(loading ? "Загрузка…" : "Ещё") { Task { await more() } }.disabled(loading)
            } else if items.isEmpty {
                Text("Комментариев пока нет").foregroundStyle(.secondary)
            }
        }
        .padding(.horizontal, 16)
        .task { await more() }
    }

    private func more() async {
        guard !loading, hasNext else { return }
        loading = true; errorText = nil
        do {
            let p = try await Api.comments(releaseId, page: page)
            items += p.items; hasNext = p.hasNext; page += 1
        } catch {
            errorText = humanMessage(error); hasNext = false
        }
        loading = false
    }

    private func send() {
        let msg = text.trimmingCharacters(in: .whitespaces)
        Task {
            do {
                try await Api.addComment(releaseId, msg)
                text = ""; items = []; page = 0; hasNext = true
                await more()
            } catch { errorText = humanMessage(error) }
        }
    }
}
