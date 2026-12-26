import SwiftUI

// Просмотр как в Anixart: «Смотреть» → отдельный экран озвучек → отдельный экран серий.

struct VoiceoversView: View {
    let releaseId: Int64
    @Environment(\.pal) private var pal

    var body: some View {
        Loadable(id: "voiceovers-\(releaseId)", load: { try await Api.dubbers(releaseId) }) { dubbers in
            ScrollView {
                LazyVStack(spacing: 8) {
                    if dubbers.isEmpty { Text("Озвучек пока нет").foregroundStyle(pal.muted).padding(32) }
                    ForEach(dubbers) { d in
                        NavigationLink(value: Route.episodes(releaseId, d)) { row(d) }.buttonStyle(.plain)
                    }
                }
                .padding(12)
            }
        }
        .aniScreen()
        .navigationTitle("Выбор озвучки")
        .navigationBarTitleDisplayMode(.inline)
    }

    private func row(_ d: Dubber) -> some View {
        HStack(spacing: 12) {
            Poster(url: d.icon ?? "").frame(width: 46, height: 46).clipShape(Circle())
            VStack(alignment: .leading, spacing: 2) {
                Text(d.name).font(.body.weight(.semibold)).foregroundStyle(pal.text)
                Text("\(d.episodesCount ?? 0) серий · \(d.viewCount ?? 0) просмотров").font(.caption).foregroundStyle(pal.muted)
            }
            Spacer()
            Image(systemName: "chevron.right").font(.footnote).foregroundStyle(pal.muted)
        }
        .padding(12).aniCard()
    }
}

struct EpisodesView: View {
    let releaseId: Int64
    let dubber: Dubber

    var body: some View {
        Loadable(id: "episodes-\(releaseId)-\(dubber.id)", load: { try await Api.release(releaseId) }) {
            EpisodesBody(r: $0, dubber: dubber)
        }
        .aniScreen()
        .navigationTitle(dubber.name)
        .navigationBarTitleDisplayMode(.inline)
    }
}

@MainActor
final class EpisodesModel: ObservableObject {
    let releaseId: Int64
    let dubber: Dubber
    @Published var sources: [Source] = []
    @Published var source: Source?
    @Published var episodes: [Episode] = []
    @Published var loading = true
    @Published var error: String?

    init(_ id: Int64, _ dubber: Dubber) { releaseId = id; self.dubber = dubber }

    func start(remember: Bool) async {
        loading = true; error = nil
        do {
            sources = try await Api.sources(releaseId, dubber.id)
            let mem: RememberedSource? = remember ? (try? await Api.rememberedSource(releaseId)) ?? nil : nil
            source = sources.first { $0.id == mem?.sourceId } ?? sources.first
            if source == nil { loading = false; return }
            await loadEpisodes(remember: remember)
        } catch {
            self.error = humanMessage(error); loading = false
        }
    }

    func select(source s: Source, remember: Bool) async {
        source = s
        await loadEpisodes(remember: remember)
    }

    private func loadEpisodes(remember: Bool) async {
        guard let s = source else { return }
        loading = true; error = nil
        do {
            episodes = try await Api.episodes(releaseId, dubber.id, s.id)
            if remember { try? await Api.rememberSource(releaseId, dubber, s) }
        } catch { self.error = humanMessage(error) }
        loading = false
    }
}

private struct Chooser: Identifiable {
    let id = UUID()
    let media: ResolvedMedia
    let ep: Episode
    var markers: SkipMarkers?
}

private struct EpisodesBody: View {
    let r: Release
    @EnvironmentObject var app: AppState
    @EnvironmentObject var downloads: DownloadStore
    @StateObject private var model: EpisodesModel
    @State private var busyPos = -1
    @State private var chooser: Chooser?
    @State private var alertText: String?

    init(r: Release, dubber: Dubber) {
        self.r = r
        _model = StateObject(wrappedValue: EpisodesModel(r.id, dubber))
    }

    var body: some View {
        ScrollView {
            VStack(alignment: .leading, spacing: 0) {
                if model.sources.count > 1 {
                    Menu {
                        ForEach(model.sources) { s in
                            Button {
                                Task { await model.select(source: s, remember: app.settings.rememberSource) }
                            } label: {
                                if s.id == model.source?.id { Label(s.name, systemImage: "checkmark") } else { Text(s.name) }
                            }
                        }
                    } label: {
                        DropdownLabel(title: "Источник", value: model.source?.name ?? "—")
                    }
                    .padding(.horizontal, 16).padding(.top, 12)
                }
                if !model.episodes.isEmpty { SectionTitle("Серии (\(model.episodes.count))") }
                episodesList
            }
            .padding(.bottom, 24)
        }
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
