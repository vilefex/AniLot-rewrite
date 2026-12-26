import SwiftUI

struct ReleaseView: View {
    let id: Int64
    var body: some View {
        Loadable(id: "release-\(id)", load: { try await Api.release(id) }) { ReleaseBody(r: $0) }
            .navigationBarTitleDisplayMode(.inline)
    }
}

private struct ReleaseBody: View {
    let r: Release
    @EnvironmentObject var app: AppState
    @Environment(\.pal) private var pal
    @State private var listStatus: Int
    @State private var favorite: Bool
    @State private var myVote: Int
    @State private var avatar = ""
    @State private var showVideos = false
    @State private var galleryIndex: Int?
    @State private var alertText: String?

    private let statuses: [(Int, String)] = [(0, "Не в списке"), (1, "Смотрю"), (2, "В планах"), (3, "Просмотрено"), (4, "Отложено"), (5, "Брошено")]

    init(r: Release) {
        self.r = r
        _listStatus = State(initialValue: r.profileListStatus)
        _favorite = State(initialValue: r.isFavorite)
        _myVote = State(initialValue: r.myVote)
    }

    var body: some View {
        ScrollView {
            VStack(alignment: .leading, spacing: 0) {
                header
                actions

                if showVideos { VideosSection(releaseId: r.id).padding(.top, 12) }

                if !r.description.isEmpty {
                    SectionTitle("Описание")
                    Text(r.description).font(.subheadline).padding(.horizontal, 16)
                }

                SectionTitle("Рейтинг")
                RatingBlock(release: r, myVote: myVote, avatar: avatar) { vote($0) }

                SectionTitle("В списках")
                ListStatsBlock(release: r, status: listStatus)

                if !r.screenshotImages.isEmpty {
                    SectionTitle("Кадры")
                    ScrollView(.horizontal, showsIndicators: false) {
                        LazyHStack(spacing: 12) {
                            ForEach(Array(r.screenshotImages.enumerated()), id: \.offset) { i, u in
                                Poster(url: u).frame(width: 260, height: 146).clipShape(RoundedRectangle(cornerRadius: 10))
                                    .onTapGesture { galleryIndex = i }
                            }
                        }.padding(.horizontal, 16)
                    }
                    .frame(height: 146)
                }

                if !r.relatedReleases.isEmpty { SectionTitle("Связанное"); ReleaseStrip(items: r.relatedReleases) }
                if !r.recommendedReleases.isEmpty { SectionTitle("Похожее"); ReleaseStrip(items: r.recommendedReleases) }

                SectionTitle("Комментарии")
                CommentsPreview(releaseId: r.id, count: r.commentCount)
            }
            .padding(.bottom, 24)
        }
        .aniScreen()
        .task {
            if app.authorized { avatar = (try? await Api.profile(app.session.profileId).avatar) ?? "" }
        }
        .fullScreenCover(isPresented: Binding(get: { galleryIndex != nil }, set: { if !$0 { galleryIndex = nil } })) {
            ShotGallery(urls: r.screenshotImages, index: galleryIndex ?? 0)
        }
        .alert("Ошибка", isPresented: Binding(get: { alertText != nil }, set: { if !$0 { alertText = nil } })) {
            Button("OK", role: .cancel) {}
        } message: { Text(alertText ?? "") }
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
                if r.grade > 0 { Text(String(format: "★ %.1f", r.grade)).font(.subheadline.weight(.bold)).foregroundStyle(.tint) }
                ForEach(Array(facts.enumerated()), id: \.offset) { _, f in
                    Text("\(f.0): \(f.1)").font(.footnote).foregroundStyle(.secondary)
                }
            }
        }.padding(16)
    }

    private var actions: some View {
        VStack(spacing: 8) {
            if r.isPlayDisabled == true {
                Text("Просмотр этого релиза недоступен").font(.footnote).foregroundStyle(.secondary)
            } else {
                NavigationLink(value: Route.voiceovers(r.id)) {
                    Label("Смотреть", systemImage: "play.fill").font(.headline).frame(maxWidth: .infinity).padding(.vertical, 6)
                }
                .buttonStyle(AniButtonStyle())
            }
            if app.authorized {
                Menu {
                    ForEach(statuses, id: \.0) { sid, label in
                        Button {
                            changeStatus(sid)
                        } label: {
                            if sid == listStatus { Label(label, systemImage: "checkmark") } else { Text(label) }
                        }
                    }
                } label: {
                    DropdownLabel(title: "Мой список", value: statuses.first { $0.0 == listStatus }?.1 ?? "Не в списке")
                }
            }
            FlowLayout(spacing: 8) {
                NavigationLink(value: Route.comments(r.id)) { Text("💬 \(r.commentCount)") }.buttonStyle(AniButtonStyle(primary: false))
                Chip(title: "🎞 Видео", selected: showVideos) { showVideos.toggle() }
                if app.authorized {
                    Chip(title: favorite ? "♥ В избранном" : "♡ В избранное", selected: favorite) { toggleFavorite() }
                }
            }
        }.padding(.horizontal, 16)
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
