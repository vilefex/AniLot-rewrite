import SwiftUI

/// Общее состояние загрузок (очередь живёт в Rust-ядре, как `AniLotApp::jobs` на desktop).
/// Опрос идёт раз в полсекунды, пока есть активные задачи, иначе — раз в несколько секунд.
@MainActor
final class DownloadStore: ObservableObject {
    @Published var jobs: [DownloadJob] = []
    @Published var groups: [DownloadGroup] = []
    @Published var downloaded: Set<String> = []
    @Published var totalSize: Int64 = 0
    private var polling: Task<Void, Never>?

    static func key(_ rid: Int64, _ sid: Int64, _ pos: Int) -> String { "\(rid):\(sid):\(pos)" }

    func isDownloaded(_ rid: Int64, _ sid: Int64, _ pos: Int) -> Bool { downloaded.contains(Self.key(rid, sid, pos)) }

    func job(_ rid: Int64, _ sid: Int64, _ pos: Int) -> DownloadJob? {
        jobs.first { $0.releaseId == rid && $0.sourceId == sid && $0.position == pos && $0.active }
    }

    func refreshFiles() async {
        guard let g = try? await Api.downloads() else { return }
        groups = g
        downloaded = Set(g.flatMap { $0.items }.map { Self.key($0.releaseId, $0.sourceId, $0.position) })
        totalSize = await Api.downloadsSize()
    }

    func refreshJobs() async {
        if let list = try? await Api.downloadJobs() { jobs = list }
    }

    func start() {
        guard polling == nil else { return }
        polling = Task { [weak self] in
            await self?.refreshFiles()
            var wasActive = false
            while !Task.isCancelled {
                guard let self else { return }
                let doneBefore = self.jobs.filter { $0.phase == "done" }.count
                await self.refreshJobs()
                let active = self.jobs.contains { $0.active }
                // Серия докачалась — обновляем список файлов.
                if self.jobs.filter({ $0.phase == "done" }).count != doneBefore || (wasActive && !active) {
                    await self.refreshFiles()
                }
                wasActive = active
                try? await Task.sleep(nanoseconds: active ? 500_000_000 : 2_500_000_000)
            }
        }
    }
}

/// Кнопка в строке серии: ⬇ скачать · круг прогресса · ✓ уже на устройстве.
struct EpisodeDownloadButton: View {
    @EnvironmentObject var store: DownloadStore
    @EnvironmentObject var app: AppState
    @Environment(\.pal) private var pal
    let release: Release
    let source: Source
    let episode: Episode
    @State private var message: String?
    @State private var resolving = false
    @State private var qualities: [String]?

    var body: some View {
        Group {
            if store.isDownloaded(release.id, source.id, episode.position) {
                Image(systemName: "checkmark.circle.fill").foregroundStyle(pal.success)
            } else if let job = store.job(release.id, source.id, episode.position) {
                Button { Task { await Api.downloadCancel(job.id); await store.refreshJobs() } } label: {
                    ZStack {
                        if job.phase == "downloading" {
                            ProgressView(value: job.progress).progressViewStyle(.circular)
                        } else {
                            ProgressView()
                        }
                        Image(systemName: "xmark").font(.system(size: 8, weight: .bold))
                    }
                    .frame(width: 24, height: 24)
                }
                .buttonStyle(.plain)
            } else if resolving {
                ProgressView()
            } else {
                Button { Task { await startDownload() } } label: { Image(systemName: "arrow.down.circle").foregroundStyle(pal.muted) }
                    .buttonStyle(.plain)
            }
        }
        .frame(width: 32, height: 32)
        .confirmationDialog(
            "Качество загрузки",
            isPresented: Binding(get: { qualities != nil }, set: { if !$0 { qualities = nil } }),
            titleVisibility: .visible
        ) {
            ForEach(qualities ?? [], id: \.self) { q in
                Button(qualityLabel(q)) { Task { await enqueue(q) } }
            }
            Button("Отмена", role: .cancel) {}
        } message: {
            Text("Постоянное качество можно задать в Настройки → Загрузки.")
        }
        .alert("Загрузки", isPresented: Binding(get: { message != nil }, set: { if !$0 { message = nil } })) {
            Button("OK", role: .cancel) {}
        } message: {
            Text(message ?? "")
        }
    }

    private func enqueue(_ quality: String) async {
        do {
            let queued = try await Api.downloadEnqueue(release, source, episode, quality: quality)
            message = queued ? "Серия поставлена в очередь" : "Эта серия уже скачана или в очереди"
            await store.refreshJobs()
        } catch { message = humanMessage(error) }
    }

    /// Постоянное качество из настроек — качаем сразу; «Спрашивать» — показываем качества, доступные у этой серии.
    private func startDownload() async {
        let fixed = app.settings.downloadQuality
        if !fixed.isEmpty && fixed != "ask" {
            await enqueue(fixed)
            return
        }
        resolving = true
        defer { resolving = false }
        do {
            let target = try await Api.episodeTarget(release.id, source.id, episode.position)
            let media = try await Api.resolve(target.url.isEmpty ? episode.url : target.url)
            qualities = downloadQualityOptions(media)
        } catch { message = humanMessage(error) }
    }
}

struct DownloadsView: View {
    @EnvironmentObject var store: DownloadStore
    @EnvironmentObject var app: AppState
    @Environment(\.pal) private var pal

    var body: some View {
        ScrollView {
            LazyVStack(alignment: .leading, spacing: 8) {
                Text("Занято на устройстве: \(formatSize(store.totalSize))").font(.caption).foregroundStyle(pal.muted)

                if !store.jobs.isEmpty {
                    HStack {
                        GroupTitle("Очередь")
                        Spacer()
                        if store.jobs.contains(where: { !$0.active }) {
                            Button("Очистить список") { Task { await Api.downloadClearFinished(); await store.refreshJobs() } }
                                .font(.footnote)
                        }
                    }
                    ForEach(store.jobs) { j in jobRow(j) }
                }

                GroupTitle("Скачанные серии")
                if store.groups.isEmpty {
                    Text("Пока ничего нет. Нажмите ⬇ рядом с серией на странице релиза — загрузка идёт в фоне.")
                        .font(.subheadline).foregroundStyle(pal.muted)
                }
                ForEach(store.groups) { g in groupCard(g) }
            }
            .padding(16)
        }
        .aniScreen()
        .navigationTitle("Загрузки")
        .task { await store.refreshFiles(); await store.refreshJobs() }
    }

    private func jobRow(_ j: DownloadJob) -> some View {
        HStack(spacing: 12) {
            Poster(url: j.image).frame(width: 44, height: 66).clipShape(RoundedRectangle(cornerRadius: 8))
            VStack(alignment: .leading, spacing: 4) {
                Text(j.releaseTitle).font(.subheadline.weight(.semibold)).lineLimit(1)
                Text(j.episodeName).font(.caption).foregroundStyle(pal.muted).lineLimit(1)
                Text(j.phaseText).font(.caption)
                    .foregroundStyle(j.phase == "failed" ? pal.danger : (j.phase == "done" ? pal.success : pal.muted))
                if j.phase == "downloading" { ProgressView(value: j.progress) }
                else if j.active { ProgressView() }
            }
            Spacer()
            if j.active {
                Button { Task { await Api.downloadCancel(j.id); await store.refreshJobs() } } label: { Image(systemName: "xmark") }
            } else if j.phase == "failed" || j.phase == "cancelled" {
                Button { Task { await Api.downloadRetry(j.id); await store.refreshJobs() } } label: { Image(systemName: "arrow.clockwise") }
            }
        }
        .padding(12)
        .aniCard()
    }

    private func groupCard(_ g: DownloadGroup) -> some View {
        VStack(alignment: .leading, spacing: 10) {
            let first = g.items.first
            let total = g.items.reduce(Int64(0)) { $0 + $1.size }
            HStack(spacing: 12) {
                Poster(url: first?.image ?? "").frame(width: 52, height: 78).clipShape(RoundedRectangle(cornerRadius: 8))
                VStack(alignment: .leading, spacing: 2) {
                    Text(g.title).font(.body.weight(.bold)).lineLimit(2)
                    Text("\(g.items.count) сер. · \(formatSize(total))").font(.caption).foregroundStyle(pal.muted)
                }
                Spacer()
                if let first {
                    NavigationLink(value: Route.release(first.releaseId)) { Image(systemName: "info.circle") }
                }
            }
            ForEach(g.items) { d in
                HStack {
                    VStack(alignment: .leading, spacing: 2) {
                        Text(d.episodeName.isEmpty ? "\(d.position) серия" : d.episodeName).lineLimit(1)
                        Text(formatSize(d.size)).font(.caption2).foregroundStyle(pal.muted)
                    }
                    Spacer()
                    Button { Players.openFile(path: d.path) } label: { Image(systemName: "play.fill").foregroundStyle(pal.accent) }
                        .buttonStyle(.borderless)
                    Button { Task { await Api.downloadRemove(d.path); await store.refreshFiles() } } label: {
                        Image(systemName: "trash").foregroundStyle(pal.muted)
                    }.buttonStyle(.borderless)
                }
            }
        }
        .padding(12)
        .frame(maxWidth: .infinity, alignment: .leading)
        .aniCard()
    }
}

/// Трейлеры и видео релиза (блок «Видео» на странице релиза).
struct VideosSection: View {
    @Environment(\.pal) private var pal
    let releaseId: Int64

    var body: some View {
        Loadable(id: "videos-\(releaseId)", load: { try await Api.releaseVideos(releaseId) }) { blocks in
            let videos = blocks.flatMap { b in b.videos.map { (b.category?.name ?? $0.category?.name ?? "", $0) } }
            if videos.isEmpty {
                Text("Видео нет").foregroundStyle(pal.muted).padding(16)
            } else {
                ScrollView(.horizontal, showsIndicators: false) {
                    LazyHStack(alignment: .top, spacing: 10) {
                        ForEach(Array(videos.enumerated()), id: \.offset) { _, item in
                            let (cat, v) = item
                            Button { Players.openURL(v.url.isEmpty ? v.playerUrl : v.url) } label: {
                                VStack(alignment: .leading, spacing: 4) {
                                    Poster(url: v.image).aspectRatio(16.0 / 9.0, contentMode: .fit)
                                        .clipShape(RoundedRectangle(cornerRadius: 12))
                                    Text(v.title).font(.caption).lineLimit(2).multilineTextAlignment(.leading).foregroundStyle(pal.text)
                                    if !cat.isEmpty { Text(cat).font(.caption2).foregroundStyle(pal.muted) }
                                }
                                .frame(width: 200)
                            }
                            .buttonStyle(.plain)
                        }
                    }
                    .padding(.horizontal, 16)
                }
            }
        }
        .frame(height: 150)
    }
}
