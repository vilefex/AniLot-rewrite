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
    /// Раскрытый блок под кнопками действий — как на ПК (комментарии / видео).
    @State private var panel: Panel = .none
    @State private var galleryIndex: Int?
    @State private var busyPos = -1
    @State private var chooser: Chooser?
    @EnvironmentObject var downloads: DownloadStore
    @State private var alertText: String?

    private enum Panel { case none, comments, videos }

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
                panelView

                // Страница одинакова на всех устройствах: список → оценка → описание → серии → кадры → связанное.
                if app.authorized {
                    SectionTitle("Мой список")
                    FlowLayout(spacing: 8) {
                        ForEach(statuses.filter { $0.0 != 0 }, id: \.0) { sid, label in
                            Chip(title: label, selected: listStatus == sid) { changeStatus(listStatus == sid ? 0 : sid) }
                        }
                    }.padding(.horizontal, 16)

                    SectionTitle("Моя оценка")
                    FlowLayout(spacing: 8) {
                        ForEach(1...5, id: \.self) { n in
                            Chip(title: "\(n) ★", selected: myVote == n) { vote(myVote == n ? 0 : n) }
                        }
                    }.padding(.horizontal, 16)
                }

                if !r.description.isEmpty {
                    SectionTitle("Описание")
                    Text(r.description).font(.subheadline).padding(.horizontal, 16)
                }

                SectionTitle("Серии")
                if r.isPlayDisabled == true {
                    Text("Просмотр этого релиза недоступен").font(.footnote).foregroundStyle(.secondary).padding(.horizontal, 16)
                } else {
                    chips
                    episodesList
                }

                if !r.screenshotImages.isEmpty {
                    SectionTitle("Кадры")
                    FlowLayout(spacing: 12) {
                        ForEach(Array(r.screenshotImages.enumerated()), id: \.offset) { i, u in
                            Poster(url: u).frame(width: 240, height: 135).clipShape(RoundedRectangle(cornerRadius: 10))
                                .onTapGesture { galleryIndex = i }
                        }
                    }.padding(.horizontal, 16)
                }

                if !r.relatedReleases.isEmpty { SectionTitle("Связанное"); ReleaseStrip(items: r.relatedReleases) }
                if !r.recommendedReleases.isEmpty { SectionTitle("Похожее"); ReleaseStrip(items: r.recommendedReleases) }
            }
            .padding(.bottom, 24)
        }
        .aniScreen()
        .task { await model.start(remember: app.settings.rememberSource) }
        .fullScreenCover(isPresented: Binding(get: { galleryIndex != nil }, set: { if !$0 { galleryIndex = nil } })) {
            ShotGallery(urls: r.screenshotImages, index: galleryIndex ?? 0)
        }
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

    /// Те же поля и тот же порядок, что на странице релиза на ПК.
    private var facts: [(String, String)] {
        [
            ("Год", r.year),
            ("Тип", r.category?.name ?? ""),
            ("Статус", r.status?.name ?? ""),
            ("Серии", r.episodesText),
            ("Длительность", r.duration > 0 ? "\(r.duration) мин." : ""),
            ("Страна", r.country),
            ("Студия", r.studio),
            ("Жанры", r.genres),
            ("Источник", r.source ?? ""),
        ].filter { !$0.1.trimmingCharacters(in: .whitespaces).isEmpty }
    }

    private var header: some View {
        HStack(alignment: .top, spacing: 16) {
            Poster(url: r.image, thumb: false)
                .frame(width: 140, height: 210)
                .clipShape(RoundedRectangle(cornerRadius: 12))
            VStack(alignment: .leading, spacing: 4) {
                Text(r.title).font(.title3.bold())
                if !r.titleOriginal.isEmpty { Text(r.titleOriginal).font(.footnote).foregroundStyle(.secondary) }
                if r.grade > 0 { Text(String(format: "★ %.2f · %d голосов", r.grade, r.voteCount)).font(.footnote).foregroundStyle(.tint) }
                ForEach(Array(facts.enumerated()), id: \.offset) { _, f in
                    Text("\(f.0): \(f.1)").font(.footnote).foregroundStyle(.secondary)
                }
            }
        }.padding(16)
    }

    private var actions: some View {
        FlowLayout(spacing: 8) {
            Chip(title: "💬 \(r.commentCount)", selected: panel == .comments) { panel = panel == .comments ? .none : .comments }
            Chip(title: "🎞 Видео", selected: panel == .videos) { panel = panel == .videos ? .none : .videos }
            if app.authorized {
                Chip(title: favorite ? "♥ В избранном" : "♡ В избранное", selected: favorite) { toggleFavorite() }
            }
        }.padding(.horizontal, 16)
    }

    @ViewBuilder
    private var panelView: some View {
        switch panel {
        case .comments: CommentsSection(releaseId: r.id).padding(.top, 12)
        case .videos: VideosSection(releaseId: r.id).padding(.top, 12)
        case .none: EmptyView()
        }
    }

    @ViewBuilder
    private var chips: some View {
        if !model.dubbers.isEmpty {
            SectionTitle("Озвучка")
            FlowLayout(spacing: 8) {
                ForEach(model.dubbers) { d in
                    DubberChip(dubber: d, selected: d.id == model.dubber?.id) {
                        Task { await model.select(dubber: d, remember: app.settings.rememberSource) }
                    }
                }
            }.padding(.horizontal, 16)
        }
        if !model.sources.isEmpty {
            SectionTitle("Источник")
            FlowLayout(spacing: 8) {
                ForEach(model.sources) { s in
                    Chip(title: label(s.name, s.episodesCount), selected: s.id == model.source?.id) {
                        Task { await model.select(source: s, remember: app.settings.rememberSource) }
                    }
                }
            }.padding(.horizontal, 16)
        }
        if !model.episodes.isEmpty { SectionTitle("Серии (\(model.episodes.count))") }
    }

    private func label(_ name: String, _ count: Int?) -> String {
        if let count, count > 0 { return "\(name) · \(count)" }
        return name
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
            // Скачанная серия открывается без сети — через системное меню «Открыть в…» (VLC, Infuse, nPlayer…).
            if !choose, let local = await Api.downloadedPath(r.id, s.id, ep.position) {
                if app.settings.player == "Builtin" && !app.settings.openDownloadsInSystemPlayer {
                    startBuiltin(ResolvedMedia(provider: "", variants: [], headers: [], subtitles: [], picked: nil), local, ep, markers)
                    return
                }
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

    /// Встроенный плеер (libmpv): соседние серии открываются в том же плеере, «просмотрено» — по порогу из ядра.
    private func startBuiltin(_ media: ResolvedMedia, _ url: String, _ ep: Episode, _ markers: SkipMarkers?) {
        guard let s = model.source else { return }
        let list = model.episodes
        let release = r
        func request(_ m: ResolvedMedia, _ u: String, _ e: Episode, _ mk: SkipMarkers?) -> PlayerLaunch {
            PlayerLaunch(media: m, url: u, title: "\(release.title) — \(e.displayName)", markers: mk, releaseId: release.id, sourceId: s.id,
                         position: Int64(e.position), index: list.firstIndex { $0.position == e.position } ?? 0, count: list.count,
                         releaseTitle: release.title, episodeName: e.displayName)
        }
        let aniskip = app.settings.aniskip
        // `from` — серия, которая играет в момент нажатия: переход считается от неё, а не от `ep`, с которой плеер открыли.
        PlayerPresenter.present(request(media, url, ep, markers), step: { from, delta in
            guard let i = list.firstIndex(where: { Int64($0.position) == from }), list.indices.contains(i + delta) else { return nil }
            let next = list[i + delta]
            let mk: SkipMarkers? = aniskip ? await Api.aniskip(release.id, next.position) : nil
            if let local = await Api.downloadedPath(release.id, s.id, next.position) {
                return request(ResolvedMedia(provider: "", variants: [], headers: [], subtitles: [], picked: nil), local, next, mk)
            }
            guard let target = try? await Api.episodeTarget(release.id, s.id, next.position),
                  let m = try? await Api.resolve(target.url.isEmpty ? next.url : target.url),
                  let picked = m.picked ?? m.variants.first?.url else { return nil }
            return request(m, picked, next, mk)
        }, onWatched: { position in
            // Номер серии из события «просмотрено»: отмечается именно она, а не та, что была открыта первой.
            if let watched = list.first(where: { Int64($0.position) == position }) { markWatchedIfNeeded(watched) }
        })
    }

    private func start(_ media: ResolvedMedia, _ url: String, _ ep: Episode) {
        if app.settings.player == "Builtin" {
            Task { startBuiltin(media, url, ep, app.settings.aniskip ? await Api.aniskip(r.id, ep.position) : nil) }
            return
        }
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

/// Полноэкранная галерея кадров (нажатие на кадр, как на ПК).
private struct ShotGallery: View {
    let urls: [String]
    @State private var index: Int
    @Environment(\.dismiss) private var dismiss

    init(urls: [String], index: Int) {
        self.urls = urls
        _index = State(initialValue: index)
    }

    var body: some View {
        ZStack(alignment: .topTrailing) {
            Color.black.ignoresSafeArea()
            TabView(selection: $index) {
                ForEach(Array(urls.enumerated()), id: \.offset) { i, u in
                    Poster(url: u, thumb: false).aspectRatio(16.0 / 9.0, contentMode: .fit).tag(i)
                }
            }
            .tabViewStyle(.page(indexDisplayMode: .never))
            Button { dismiss() } label: {
                Image(systemName: "xmark.circle.fill").font(.title).foregroundStyle(.white)
            }.padding()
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
