import SwiftUI

// ───────── Изображения ─────────

actor ImageGate {
    private var running = 0
    private var waiters: [CheckedContinuation<Void, Never>] = []

    func acquire() async {
        if running < 4 { running += 1; return }
        await withCheckedContinuation { waiters.append($0) }
    }

    func release() {
        if waiters.isEmpty { running -= 1 } else { waiters.removeFirst().resume() }
    }
}

enum ImageStore {
    static let cache = NSCache<NSString, UIImage>()
    static let gate = ImageGate()

    static func load(_ url: String, thumb: Bool) async -> UIImage? {
        guard !url.isEmpty else { return nil }
        let key = "\(thumb ? "s" : "o")|\(url)" as NSString
        if let hit = cache.object(forKey: key) { return hit }
        await gate.acquire()
        // Файл кладёт в кэш Rust-ядро: HTTPS-апгрейд → альтернативное подключение → прокси
        let img: UIImage? = await Task.detached(priority: .utility) { () -> UIImage? in
            guard let path = try? Api.engine.imagePath(url: url, thumb: thumb) else { return nil }
            return UIImage(contentsOfFile: path)
        }.value
        await gate.release()
        if let img { cache.setObject(img, forKey: key) }
        return img
    }
}

struct Poster: View {
    let url: String
    var thumb = true
    @State private var image: UIImage?

    var body: some View {
        Color.gray.opacity(0.18)
            .overlay {
                if let image { Image(uiImage: image).resizable().scaledToFill() }
            }
            .clipped()
            .task(id: url) { image = await ImageStore.load(url, thumb: thumb) }
    }
}

struct Badge: View {
    let text: String
    var body: some View {
        Text(text)
            .font(.system(size: 11))
            .foregroundStyle(.white)
            .padding(.horizontal, 6).padding(.vertical, 2)
            .background(Color.black.opacity(0.72), in: RoundedRectangle(cornerRadius: 6))
            .padding(6)
    }
}

struct ReleaseCard: View {
    let r: Release

    var body: some View {
        NavigationLink(value: Route.release(r.id)) {
            VStack(alignment: .leading, spacing: 6) {
                Poster(url: r.image)
                    .aspectRatio(2.0 / 3.0, contentMode: .fit)
                    .clipShape(RoundedRectangle(cornerRadius: 12))
                    .overlay(alignment: .bottomLeading) { if !r.episodesText.isEmpty { Badge(text: r.episodesText) } }
                    .overlay(alignment: .topTrailing) { if r.grade > 0 { Badge(text: String(format: "★ %.1f", r.grade)) } }
                Text(r.title)
                    .font(.footnote)
                    .lineLimit(2)
                    .multilineTextAlignment(.leading)
                    .foregroundStyle(.primary)
                    .frame(maxWidth: .infinity, alignment: .leading)
            }
        }
        .buttonStyle(.plain)
    }
}

struct ReleaseStrip: View {
    let items: [Release]
    var body: some View {
        ScrollView(.horizontal, showsIndicators: false) {
            LazyHStack(alignment: .top, spacing: 10) {
                ForEach(Array(items.enumerated()), id: \.offset) { _, r in
                    ReleaseCard(r: r).frame(width: 120)
                }
            }
            .padding(.horizontal, 16)
        }
    }
}

struct SectionTitle: View {
    let text: String
    init(_ text: String) { self.text = text }
    var body: some View {
        Text(text).font(.subheadline.weight(.semibold)).foregroundStyle(.tint).padding(.horizontal, 16).padding(.top, 16).padding(.bottom, 8)
            .frame(maxWidth: .infinity, alignment: .leading)
    }
}

// ───────── Загрузка данных ─────────

enum Phase<V> {
    case loading
    case ok(V)
    case failed(String)
}

struct Loadable<T, Content: View>: View {
    let id: String
    let load: () async throws -> T
    let content: (T) -> Content
    @State private var phase: Phase<T> = .loading
    @State private var attempt = 0

    init(id: String, load: @escaping () async throws -> T, @ViewBuilder content: @escaping (T) -> Content) {
        self.id = id
        self.load = load
        self.content = content
    }

    var body: some View {
        Group {
            switch phase {
            case .loading:
                ProgressView().frame(maxWidth: .infinity, maxHeight: .infinity)
            case .ok(let value):
                content(value)
            case .failed(let message):
                VStack(spacing: 8) {
                    Text(message).font(.footnote).foregroundStyle(.red).multilineTextAlignment(.center)
                    Button("Повторить") { attempt += 1 }
                }
                .padding(24).frame(maxWidth: .infinity, maxHeight: .infinity)
            }
        }
        .task(id: "\(id)#\(attempt)") {
            phase = .loading
            do { phase = .ok(try await load()) }
            catch is CancellationError {
                // Не оставляем экран с вечным ProgressView после отмены SwiftUI task.
                phase = .failed("Загрузка прервана. Нажмите «Повторить».")
            }
            catch { phase = .failed(humanMessage(error)) }
        }
    }
}

/// Постраничная загрузка: следующая страница подгружается, когда дошли до конца списка.
@MainActor
final class Paged<T: Decodable>: ObservableObject {
    @Published var items: [T] = []
    @Published var hasNext = true
    @Published var loading = false
    @Published var error: String?
    /// Сколько страниц уже загружено.
    private(set) var page = 0
    /// Растёт при `reload()`: ответы на запросы прошлого поколения отбрасываются.
    private var generation = 0
    private let loader: (Int) async throws -> Page<T>

    init(_ loader: @escaping (Int) async throws -> Page<T>) { self.loader = loader }

    func more() {
        guard !loading, hasNext else { return }
        loading = true
        error = nil
        let current = generation
        Task { @MainActor in
            do {
                let p = try await loader(page)
                guard current == generation else { return }
                items += p.items
                hasNext = p.hasNext
                page += 1
            } catch {
                guard current == generation else { return }
                self.error = humanMessage(error)
            }
            loading = false
        }
    }

    /// Загружает список заново с первой страницы.
    func reload() {
        generation += 1
        items = []
        page = 0
        hasNext = true
        loading = false
        more()
    }
}

struct PagedFooter<T: Decodable>: View {
    @ObservedObject var paged: Paged<T>
    var body: some View {
        Group {
            if let e = paged.error {
                VStack {
                    Text(e).font(.footnote).foregroundStyle(.red)
                    Button("Повторить") { paged.more() }
                }.padding()
            } else if paged.hasNext {
                ProgressView().padding().id(paged.items.count).onAppear { paged.more() }
            } else if paged.items.isEmpty {
                Text("Ничего не найдено").foregroundStyle(.secondary).padding(32)
            }
        }
        .frame(maxWidth: .infinity)
    }
}

struct PagedGrid: View {
    @StateObject private var paged: Paged<Release>
    init(load: @escaping (Int) async throws -> Page<Release>) {
        _paged = StateObject(wrappedValue: Paged(load))
    }

    var body: some View {
        ScrollView {
            LazyVGrid(columns: [GridItem(.adaptive(minimum: 108), spacing: 10)], spacing: 12) {
                ForEach(Array(paged.items.enumerated()), id: \.offset) { _, r in ReleaseCard(r: r) }
            }
            .padding(12)
            PagedFooter(paged: paged)
        }
    }
}

// ───────── Перенос по строкам (как `flex-wrap` на ПК) ─────────

/// Раскладывает элементы в строку и переносит на следующую, когда ширины не хватает.
/// Нужен, чтобы чипы и кадры на странице релиза вели себя так же, как на ПК.
struct FlowLayout: Layout {
    var spacing: CGFloat = 8

    func sizeThatFits(proposal: ProposedViewSize, subviews: Subviews, cache: inout ()) -> CGSize {
        let maxWidth = proposal.width ?? .infinity
        var x: CGFloat = 0, y: CGFloat = 0, rowHeight: CGFloat = 0, width: CGFloat = 0
        for view in subviews {
            let size = view.sizeThatFits(.unspecified)
            if x > 0 && x + size.width > maxWidth { x = 0; y += rowHeight + spacing; rowHeight = 0 }
            x += size.width + spacing
            rowHeight = max(rowHeight, size.height)
            width = max(width, x - spacing)
        }
        return CGSize(width: width, height: y + rowHeight)
    }

    func placeSubviews(in bounds: CGRect, proposal: ProposedViewSize, subviews: Subviews, cache: inout ()) {
        var x = bounds.minX, y = bounds.minY, rowHeight: CGFloat = 0
        for view in subviews {
            let size = view.sizeThatFits(.unspecified)
            if x > bounds.minX && x + size.width > bounds.maxX { x = bounds.minX; y += rowHeight + spacing; rowHeight = 0 }
            view.place(at: CGPoint(x: x, y: y), proposal: ProposedViewSize(size))
            x += size.width + spacing
            rowHeight = max(rowHeight, size.height)
        }
    }
}
