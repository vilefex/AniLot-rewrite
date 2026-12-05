import SwiftUI
import UIKit
import QuartzCore

// MARK: - Модели (JSON PlayerSnapshot / PlayerEvent из Rust-ядра)

struct PTrack: Codable, Identifiable { var id: Int64; var title: String?; var lang: String?; var codec: String?; var selected: Bool?; var height: Int64? }
struct PQuality: Codable { var label: String; var url: String }
struct PSkip: Codable { var kind: String; var start: Double; var end: Double }
struct PSkipStatus: Codable { var active: PSkip? }
struct PHw: Codable { var requested: String?; var active: String?; var isHardware: Bool?; var fallbackReason: String? }
struct PVideo: Codable { var width: Int64?; var height: Int64?; var codec: String?; var fps: Double?; var vo: String?; var gpuApi: String? }

struct PSnapshot: Codable {
    var state: String = "Idle"
    var sessionId: Int64 = 0
    var position: Double = 0
    var duration: Double = 0
    var bufferingPercent: Double = 0
    var speed: Double = 1
    var volume: Double = 100
    var audioTracks: [PTrack] = []
    var activeAudio: Int64?
    var subtitleTracks: [PTrack] = []
    var activeSubtitle: Int64?
    var videoTracks: [PTrack] = []
    var activeVideo: Int64?
    var qualityVariants: [PQuality] = []
    var activeQuality: String = ""
    var video: PVideo = PVideo()
    var hwdec: PHw = PHw()
    var subDelay: Double = 0
    var shaderProfile: String?
    var shaderErrors: [String] = []
    var skip: PSkipStatus = PSkipStatus()
    var error: String?

    var playing: Bool { state == "Playing" }
    var progress: Double { duration > 0 ? min(max(position / duration, 0), 1) : 0 }

    init() {}
    init(from d: Decoder) throws {
        let c = try d.container(keyedBy: CodingKeys.self)
        state = (try? c.decode(String.self, forKey: .state)) ?? "Idle"
        sessionId = (try? c.decode(Int64.self, forKey: .sessionId)) ?? 0
        position = (try? c.decode(Double.self, forKey: .position)) ?? 0
        duration = (try? c.decode(Double.self, forKey: .duration)) ?? 0
        bufferingPercent = (try? c.decode(Double.self, forKey: .bufferingPercent)) ?? 0
        speed = (try? c.decode(Double.self, forKey: .speed)) ?? 1
        volume = (try? c.decode(Double.self, forKey: .volume)) ?? 100
        audioTracks = (try? c.decode([PTrack].self, forKey: .audioTracks)) ?? []
        activeAudio = try? c.decode(Int64.self, forKey: .activeAudio)
        subtitleTracks = (try? c.decode([PTrack].self, forKey: .subtitleTracks)) ?? []
        activeSubtitle = try? c.decode(Int64.self, forKey: .activeSubtitle)
        videoTracks = (try? c.decode([PTrack].self, forKey: .videoTracks)) ?? []
        activeVideo = try? c.decode(Int64.self, forKey: .activeVideo)
        qualityVariants = (try? c.decode([PQuality].self, forKey: .qualityVariants)) ?? []
        activeQuality = (try? c.decode(String.self, forKey: .activeQuality)) ?? ""
        video = (try? c.decode(PVideo.self, forKey: .video)) ?? PVideo()
        hwdec = (try? c.decode(PHw.self, forKey: .hwdec)) ?? PHw()
        subDelay = (try? c.decode(Double.self, forKey: .subDelay)) ?? 0
        shaderProfile = try? c.decode(String.self, forKey: .shaderProfile)
        shaderErrors = (try? c.decode([String].self, forKey: .shaderErrors)) ?? []
        skip = (try? c.decode(PSkipStatus.self, forKey: .skip)) ?? PSkipStatus()
        error = try? c.decode(String.self, forKey: .error)
    }
}

struct PShaderProfile: Codable, Identifiable { var id: String; var name: String; var weight: String }

private let playerDecoder: JSONDecoder = {
    let d = JSONDecoder()
    d.keyDecodingStrategy = .convertFromSnakeCase
    return d
}()

// MARK: - Запрос на воспроизведение

struct PlayerLaunch {
    var media: ResolvedMedia
    var url: String
    var title: String
    var markers: SkipMarkers?
    var releaseId: Int64
    var sourceId: Int64
    var position: Int64
    var index: Int
    var count: Int
    var releaseTitle: String
    var episodeName: String

    func ffi() -> PlayerSessionRequest {
        func span(_ a: [Double]?) -> PlayerSkipSpan? { a.flatMap { $0.count == 2 ? PlayerSkipSpan(start: $0[0], end: $0[1]) : nil } }
        return PlayerSessionRequest(
            url: url, title: title,
            headers: media.headers.map { PlayerHeader(name: $0.name, value: $0.value) },
            startSecs: 0,
            subtitles: media.subtitles.map { PlayerSubtitleSource(url: $0.url, label: $0.label, lang: "") },
            variants: media.variants.map { PlayerQualitySource(label: $0.label, url: $0.url) },
            quality: media.variants.first { $0.url == url }?.label ?? "",
            opening: span(markers?.opening), ending: span(markers?.ending), recap: span(markers?.recap),
            releaseId: releaseId, sourceId: sourceId, position: position,
            index: UInt32(max(index, 0)), count: UInt32(max(count, 0)),
            releaseTitle: releaseTitle, episodeName: episodeName
        )
    }
}

// MARK: - Модель плеера (изоляция UI-состояния на MainActor, вызовы ядра — в фоне)

@MainActor
final class PlayerModel: ObservableObject {
    @Published var snap = PSnapshot()
    @Published var message: String?
    @Published var profiles: [PShaderProfile] = []
    /// Серия, которая играет СЕЙЧАС (обновляется при каждом `open`): переходы и отметка «просмотрено» считаются от неё.
    private(set) var current: PlayerLaunch
    let handle: PlayerHandle
    /// `(номер серии, из которой переходим, ±1)` — не замыкание на исходную серию.
    let step: ((Int64, Int) async -> PlayerLaunch?)?
    /// Получает номер серии из события «просмотрено».
    let onWatched: ((Int64) -> Void)?
    private var poller: Task<Void, Never>?
    private var started = false
    private var closed = false
    private var stepping = false
    /// «Просмотрено» уходит один раз на серию `(релиз, источник, номер)`.
    private var watchedSent = Set<String>()
    /// Автопереход — один раз на поколение воспроизведения (`session_id` ядра).
    private var lastAutoNextSession: Int64 = 0
    /// После open игнорируем события предыдущего mpv-сеанса до snapshot с новым session_id.
    private var awaitingSessionStart = false
    private var sessionBeforeOpen: Int64 = 0

    // Владение видеоповерхностью. `layer` — СИЛЬНАЯ ссылка: CAMetalLayer живёт, пока mpv может им пользоваться, даже если
    // UIView уже уничтожен. Освобождается только после подтверждённого detach или после завершения close() (mpv уничтожен).
    private enum SurfaceState { case none, attached, detached, stuck }
    private var layer: CAMetalLayer?
    /// Новый слой, пришедший от SwiftUI, пока старый ещё подключён к mpv: сначала старый отключается и подтверждается,
    /// и только потом новый подключается (сильную ссылку на старый слой нельзя просто перезаписать).
    private var nextLayer: CAMetalLayer?
    /// Старые слои, отпускание которых mpv не подтвердил: живут до завершения `close()` (mpv уничтожен).
    private var retainedLayers: [CAMetalLayer] = []
    private var layerViewGone = false
    private var surfaceState = SurfaceState.none
    private var surfaceBusy = false
    private var attachFailed = false
    private var wantVideo = true
    private let surfaceQueue = DispatchQueue(label: "dev.anilot.player.surface", qos: .userInitiated)

    init(_ request: PlayerLaunch, step: ((Int64, Int) async -> PlayerLaunch?)?, onWatched: ((Int64) -> Void)?) {
        current = request
        self.step = step
        self.onWatched = onWatched
        let shaders = FileManager.default.urls(for: .applicationSupportDirectory, in: .userDomainMask)[0]
            .appendingPathComponent("anilot/shaders").path
        // Шейдеры Anime4K лежат в ресурсах приложения; ядру нужен обычный каталог.
        if let bundled = Bundle.main.resourceURL?.appendingPathComponent("Shaders"),
           let files = try? FileManager.default.contentsOfDirectory(atPath: bundled.path) {
            try? FileManager.default.createDirectory(atPath: shaders, withIntermediateDirectories: true)
            for f in files where !FileManager.default.fileExists(atPath: shaders + "/" + f) {
                try? FileManager.default.copyItem(atPath: bundled.appendingPathComponent(f).path, toPath: shaders + "/" + f)
            }
        }
        handle = Api.engine.playerCreate(shaderDir: shaders)
    }

    var playerId: UInt64 { handle.idValue() }

    /// Идемпотентно: повторный `onAppear` (в т. ч. после `close`) не запускает старый экземпляр заново.
    func start() {
        guard !started, !closed else { return }
        started = true
        open(current)
        let h = handle
        Task.detached { [weak self] in
            let text = (try? h.shaderProfiles()) ?? "[]"
            let list = (try? playerDecoder.decode([PShaderProfile].self, from: Data(text.utf8))) ?? []
            await MainActor.run { self?.profiles = list }
        }
        // События приходят из Rust-потока; здесь опрашивается очередь (10 раз в секунду), а не libmpv.
        poller = Task { [weak self] in
            while !Task.isCancelled {
                guard let h = self?.handle else { return }
                let text = await Task.detached { (try? h.pollEvents()) ?? "[]" }.value
                self?.apply(text)
                try? await Task.sleep(nanoseconds: 100_000_000)
            }
        }
    }

    private func apply(_ text: String) {
        guard !closed, let arr = (try? JSONSerialization.jsonObject(with: Data(text.utf8))) as? [[String: Any]] else { return }
        for ev in arr {
            let episode = ev["episode"] as? [String: Any]
            let episodePosition = (episode?["position"] as? NSNumber)?.int64Value
            let episodeRelease = (episode?["release_id"] as? NSNumber)?.int64Value
            let episodeSource = (episode?["source_id"] as? NSNumber)?.int64Value
            let sessionId = (ev["session_id"] as? NSNumber)?.int64Value ?? 0
            switch ev["type"] as? String {
            case "snapshot":
                if let s = ev["snapshot"], let data = try? JSONSerialization.data(withJSONObject: s),
                   let snap = try? playerDecoder.decode(PSnapshot.self, from: data) {
                    self.snap = snap
                    if awaitingSessionStart && snap.sessionId != 0 && snap.sessionId != sessionBeforeOpen {
                        awaitingSessionStart = false
                    }
                }
            case "error":
                if (ev["will_retry"] as? Bool) != true { message = ev["message"] as? String }
            case "shader_error":
                message = ev["message"] as? String
            case "watched":
                // Номер серии берётся из события, а не из `current`: после перехода «текущая» уже другая;
                // повторно одна серия не отправляется.
                if let p = episodePosition,
                   episodeRelease == current.releaseId,
                   episodeSource == current.sourceId,
                   watchedSent.insert("\(current.releaseId)/\(current.sourceId)/\(p)").inserted {
                    onWatched?(p)
                }
            case "ended":
                // Конец устаревшей серии (событие пришло после перехода) не вызывает лишний переход.
                if !awaitingSessionStart,
                   (ev["next_episode"] as? Bool) == true,
                   episodePosition == current.position,
                   episodeRelease == current.releaseId,
                   episodeSource == current.sourceId,
                   sessionId != 0,
                   sessionId == snap.sessionId,
                   sessionId != lastAutoNextSession {
                    lastAutoNextSession = sessionId
                    Task { await stepEpisode(1) }
                }
            default: break
            }
        }
    }

    func open(_ req: PlayerLaunch) {
        guard !closed else { return }
        current = req
        sessionBeforeOpen = snap.sessionId
        awaitingSessionStart = true
        let h = handle
        let r = req.ffi()
        let requestedRelease = req.releaseId
        let requestedSource = req.sourceId
        let requestedPosition = req.position
        let requestedURL = req.url
        Task.detached { [weak self] in
            do {
                try h.open(request: r)
            } catch {
                await MainActor.run {
                    guard let self,
                          self.current.releaseId == requestedRelease,
                          self.current.sourceId == requestedSource,
                          self.current.position == requestedPosition,
                          self.current.url == requestedURL else { return }
                    self.awaitingSessionStart = false
                    self.message = "\(error)"
                }
            }
        }
    }

    /// Переход ±1 относительно серии, которая играет сейчас, а не относительно серии, с которой открыли плеер.
    func stepEpisode(_ delta: Int) async {
        guard !closed, !stepping, let step else { return }
        stepping = true
        defer { stepping = false }
        let from = current.position
        let release = current.releaseId
        let source = current.sourceId
        guard let next = await step(from, delta) else { if !closed { message = "Нет такой серии" }; return }
        // Пока шёл запрос, плеер могли закрыть, открыть другой источник или перейти на другую серию.
        guard !closed, current.position == from,
              current.releaseId == release, current.sourceId == source else { return }
        open(next)
    }

    func call(_ f: @escaping @Sendable (PlayerHandle) throws -> Void) {
        guard !closed else { return }
        let h = handle
        Task.detached { [weak self] in
            do { try f(h) } catch { await MainActor.run { self?.message = "\(error)" } }
        }
    }

    // MARK: Видеоповерхность

    /// View создан (или создан заново): модель удерживает слой и, если нужно, подключает его.
    /// Если SwiftUI создал НОВЫЙ слой, пока старый подключён к mpv, замена идёт последовательно: старый слой остаётся
    /// сильной ссылкой → видеовыход отключается и подтверждается → подключается новый → старый освобождается.
    func viewReady(_ newLayer: CAMetalLayer) {
        guard !closed else { return }
        if layer === newLayer { nextLayer = nil; layerViewGone = false; syncSurface(); return }
        if nextLayer === newLayer { syncSurface(); return }
        if layer == nil {
            layer = newLayer
            layerViewGone = false
            attachFailed = false
        } else {
            nextLayer = newLayer      // прежний (`layer`) не трогаем, пока mpv может им пользоваться
        }
        syncSurface()
    }

    /// View уничтожается (`dismantleUIView`). Слой остаётся живым, пока mpv не подтвердит отпускание.
    func viewGone(_ gone: CAMetalLayer) {
        if nextLayer === gone { nextLayer = nil; return }      // ещё не подключался — освобождать безопасно
        guard layer === gone else { return }                   // уже заменён: старый слой удерживает модель
        layerViewGone = true
        syncSurface()
    }

    /// Фон: видеовыход отключается (звук продолжает играть, состояние паузы не меняется). Возврат: видео подключается снова.
    func scenePhaseChanged(_ background: Bool) {
        wantVideo = !background
        if !background { attachFailed = false }
        syncSurface()
    }

    /// Приводит фактическое состояние поверхности к желаемому. Одна операция за раз, повторные события scenePhase
    /// сходятся к одному подключению: после завершения операции состояние пересчитывается заново.
    private func syncSurface() {
        guard !closed, !surfaceBusy else { return }
        let swapping = nextLayer != nil
        let want = wantVideo && layer != nil && !layerViewGone && !swapping
        let id = playerId
        if want, surfaceState != .attached, !attachFailed, let l = layer {
            surfaceBusy = true
            let address = UInt(bitPattern: Unmanaged.passUnretained(l).toOpaque())   // `layer` удерживается моделью
            surfaceQueue.async { [weak self] in
                let ok = anilot_player_attach_surface(id, UnsafeMutableRawPointer(bitPattern: address))
                Task { @MainActor in self?.attachFinished(ok) }
            }
        } else if !want, surfaceState == .attached {
            surfaceBusy = true
            surfaceQueue.async { [weak self] in
                let confirmed = anilot_player_detach_surface(id)
                Task { @MainActor in self?.detachFinished(confirmed) }
            }
        } else if surfaceState != .attached {
            // Слой сейчас не используется mpv (или его отпускание не подтверждено и он удержан).
            if let next = nextLayer {
                if surfaceState == .stuck, let old = layer { retainedLayers.append(old) }   // не освобождаем до close()
                layer = next
                nextLayer = nil
                layerViewGone = false
                attachFailed = false
                if surfaceState == .stuck { surfaceState = .none }
                syncSurface()
            } else if layerViewGone, surfaceState != .stuck {
                layer = nil      // подключения нет и подтверждено, что слой не используется
                layerViewGone = false
            }
        }
    }

    private func attachFinished(_ ok: Bool) {
        surfaceBusy = false
        if closed { return }
        if ok { surfaceState = .attached } else {
            attachFailed = true       // без бесконечных повторов: следующая попытка — при возврате из фона / новом View
            surfaceState = surfaceState == .stuck ? .stuck : .none
            message = handle.surfaceError() ?? "Не удалось запустить libmpv"
        }
        syncSurface()
    }

    private func detachFinished(_ confirmed: Bool) {
        surfaceBusy = false
        if closed { return }
        surfaceState = confirmed ? .detached : .stuck   // .stuck: слой остаётся у модели до close()
        syncSurface()
    }

    /// Идемпотентно. Слои освобождаются только после того, как Rust завершил `shutdownPlayer()` (потоки остановлены, mpv уничтожен).
    func close() {
        guard !closed else { return }
        closed = true
        poller?.cancel()
        let h = handle
        // Замыкание САМО удерживает всё, что может использовать mpv: PlayerModel (и слабая ссылка `self`) может быть уничтожен
        // раньше, чем завершится `mpv_terminate_destroy`, и вместе с моделью исчез бы CAMetalLayer.
        let held = LayerHold(([layer, nextLayer].compactMap { $0 }) + retainedLayers)
        // Остановка потоков и mpv_terminate_destroy — вне главного потока; `shutdownPlayer()` ждёт уже идущие attach/detach.
        Task.detached { [weak self] in
            h.shutdownPlayer()
            withExtendedLifetime(held) {}   // слои живы до этой точки: mpv уже уничтожен (`held` захвачен замыканием, а не `self`)
            await MainActor.run {
                self?.layer = nil
                self?.nextLayer = nil
                self?.retainedLayers.removeAll()
                self?.surfaceState = .none
            }
        }
    }
}

// MARK: - Нативная видеоповерхность

/// Контейнер сильных ссылок на `CAMetalLayer` для фоновой задачи закрытия. Слои только удерживаются (не читаются и не меняются)
/// до завершения `mpv_terminate_destroy`, поэтому передача между потоками безопасна.
private final class LayerHold: @unchecked Sendable {
    let layers: [CAMetalLayer]
    init(_ layers: [CAMetalLayer]) { self.layers = layers }
}

/// Вид с `CAMetalLayer`: именно этот слой получает libmpv (MPVKit, Vulkan поверх MoltenVK).
/// Вид не владеет временем жизни слоя для mpv: слой удерживает `PlayerModel`.
final class MetalView: UIView {
    override class var layerClass: AnyClass { CAMetalLayer.self }
    var onReady: ((CAMetalLayer) -> Void)?
    private var configured = false

    private var metal: CAMetalLayer { layer as! CAMetalLayer }

    override func didMoveToWindow() {
        super.didMoveToWindow()
        guard window != nil else { return }
        if !configured {
            configured = true
            let l = metal
            l.pixelFormat = .bgra8Unorm
            l.framebufferOnly = true
            l.presentsWithTransaction = false
            // MoltenVK-бэкенд MPVKit рисует в SDR bgra8: режим EDR/HDR слоя не включаем, чтобы не получить несовпадение цветового пространства.
            if #available(iOS 16.0, *) { l.wantsExtendedDynamicRangeContent = false }
        }
        updateDrawableSize()
        onReady?(metal)   // модель сама отсеивает повторную передачу того же слоя
    }

    override func layoutSubviews() {
        super.layoutSubviews()
        updateDrawableSize()
    }

    /// Размер drawable в пикселях: не нулевой (нулевой размер ломает swapchain MoltenVK при повороте/сворачивании) и в масштабе экрана окна.
    private func updateDrawableSize() {
        let scale = window?.screen.scale ?? UIScreen.main.scale
        metal.contentsScale = scale
        let size = CGSize(width: max(bounds.width * scale, 1), height: max(bounds.height * scale, 1))
        if metal.drawableSize != size { metal.drawableSize = size }
    }
}

struct MPVSurface: UIViewRepresentable {
    let model: PlayerModel

    final class Coordinator { var layer: CAMetalLayer?; weak var model: PlayerModel? }
    func makeCoordinator() -> Coordinator { Coordinator() }

    func makeUIView(context: Context) -> MetalView {
        let v = MetalView()
        v.backgroundColor = .black
        let coordinator = context.coordinator
        coordinator.model = model
        v.onReady = { layer in
            coordinator.layer = layer
            // Модель удерживает слой и подключает его в фоновой очереди (создание mpv и Vulkan — не на главном потоке).
            Task { @MainActor in coordinator.model?.viewReady(layer) }
        }
        return v
    }

    func updateUIView(_ uiView: MetalView, context: Context) {}

    static func dismantleUIView(_ uiView: MetalView, coordinator: Coordinator) {
        // Слой не освобождается здесь: модель отсоединяет видеовыход, дожидается подтверждения и только потом отпускает слой.
        guard let layer = coordinator.layer else { return }
        coordinator.layer = nil
        Task { @MainActor in coordinator.model?.viewGone(layer) }
    }
}

// MARK: - Экран плеера

struct PlayerScreen: View {
    @ObservedObject var model: PlayerModel
    let dismiss: () -> Void
    @Environment(\.scenePhase) private var phase
    @State private var controls = true
    @State private var lastTouch = Date()
    @State private var panel = ""
    @State private var seeking: Double?
    private let timer = Timer.publish(every: 0.5, on: .main, in: .common).autoconnect()

    var body: some View {
        ZStack {
            Color.black.ignoresSafeArea()
            MPVSurface(model: model).ignoresSafeArea()
            gestureLayer
            if model.snap.state == "Loading" || model.snap.state == "Buffering" { ProgressView().tint(.orange).scaleEffect(1.5) }
            if let err = model.message ?? model.snap.error {
                Text(err).foregroundStyle(.red).padding(10).background(.black.opacity(0.8)).cornerRadius(8)
            }
            if controls { overlay }
        }
        .statusBarHidden(!controls)
        .persistentSystemOverlays(controls ? .automatic : .hidden)
        .onAppear { model.start() }
        .onDisappear { model.close() }
        .onReceive(timer) { _ in
            if controls, model.snap.playing, panel.isEmpty, Date().timeIntervalSince(lastTouch) > 3.5 { withAnimation { controls = false } }
        }
        // Без GPU в фоне: видеовыход отключается и подтверждается (звук продолжает играть), при возврате тот же/новый слой
        // подключается снова. Пауза/воспроизведение не трогаются: выбор пользователя сохраняется.
        .onChange(of: phase) { p in model.scenePhaseChanged(p == .background) }
    }

    private func poke() { controls = true; lastTouch = Date() }

    /// Жесты: тап — показать/скрыть, двойной тап — ±10 с, вертикальный свайп справа — громкость, слева — яркость.
    private var gestureLayer: some View {
        HStack(spacing: 0) {
            ForEach(0..<2, id: \.self) { side in
                Color.clear.contentShape(Rectangle())
                    .onTapGesture(count: 2) {
                        model.call { try $0.seekRelative(delta: side == 0 ? -10 : 10, mode: "default") }; poke()
                    }
                    .onTapGesture { withAnimation { controls ? (controls = false) : poke() } }
                    .gesture(DragGesture(minimumDistance: 12).onChanged { v in
                        let d = -Double(v.translation.height) / 4000
                        if side == 1 {
                            let nv = min(max(model.snap.volume + d * 100, 0), 130)
                            model.call { try $0.setVolume(v: nv) }
                        } else {
                            UIScreen.main.brightness = CGFloat(min(max(Double(UIScreen.main.brightness) + d, 0.02), 1))
                        }
                        poke()
                    })
            }
        }
    }

    private func name(_ t: PTrack) -> String {
        let s = [t.title ?? "", t.lang ?? ""].filter { !$0.isEmpty }.joined(separator: " · ")
        return s.isEmpty ? "Дорожка \(t.id)" : s
    }

    private func fmt(_ s: Double) -> String {
        let t = Int(max(s, 0))
        return t >= 3600 ? String(format: "%d:%02d:%02d", t / 3600, t / 60 % 60, t % 60) : String(format: "%d:%02d", t / 60, t % 60)
    }

    private var overlay: some View {
        VStack(spacing: 0) {
            HStack {
                Button("‹ Назад") { dismiss() }
                Text(model.current.title).lineLimit(1).font(.subheadline)
                Spacer()
                if model.snap.hwdec.isHardware == true { Text("HW \(model.snap.hwdec.active ?? "")").font(.caption2).foregroundStyle(.orange) }
                else if model.snap.state != "Idle" && model.snap.state != "Loading" { Text("SW").font(.caption2).foregroundStyle(.gray) }
            }
            .padding(10).background(.black.opacity(0.6))
            Spacer()
            if let seg = model.snap.skip.active {
                HStack { Spacer()
                    Button(seg.kind == "Opening" ? "Пропустить опенинг" : seg.kind == "Ending" ? "Пропустить эндинг" : "Пропустить рекап") {
                        model.call { try $0.skipCurrent() }
                    }.buttonStyle(.borderedProminent).tint(.orange).padding(12)
                }
            }
            if !panel.isEmpty { panelView.padding(12).background(.black.opacity(0.9)) }
            VStack(spacing: 6) {
                Slider(value: Binding(get: { seeking ?? model.snap.progress }, set: { seeking = $0; poke() }), in: 0...1) { editing in
                    if !editing, let f = seeking { let t = f * model.snap.duration; model.call { try $0.seek(secs: t, mode: "default") }; seeking = nil }
                }.tint(.orange)
                HStack {
                    Text("\(fmt(model.snap.position)) / \(fmt(model.snap.duration))").font(.caption)
                    if model.snap.state == "Buffering" { Text("буфер \(Int(model.snap.bufferingPercent))%").font(.caption).foregroundStyle(.gray) }
                    Spacer()
                    Button("◂|") { model.call { try $0.frameStep(forward: false) }; poke() }
                    Button("|▸") { model.call { try $0.frameStep(forward: true) }; poke() }
                }
                ScrollView(.horizontal, showsIndicators: false) {
                    HStack(spacing: 10) {
                        Button("‹ Серия") { Task { await model.stepEpisode(-1) }; poke() }
                        Button("−10") { model.call { try $0.seekRelative(delta: -10, mode: "default") }; poke() }
                        Button(model.snap.playing ? "❚❚" : "▶") { model.call { try $0.togglePause() }; poke() }.buttonStyle(.borderedProminent).tint(.orange)
                        Button("+10") { model.call { try $0.seekRelative(delta: 10, mode: "default") }; poke() }
                        Button("Серия ›") { Task { await model.stepEpisode(1) }; poke() }
                        ForEach([("speed", "\(model.snap.speed)×"), ("audio", "Аудио"), ("subs", "Субтитры"), ("quality", "Качество"), ("shaders", "Шейдеры"), ("info", "Инфо")], id: \.0) { id, label in
                            Button(label) { panel = panel == id ? "" : id; poke() }.buttonStyle(.bordered).tint(panel == id ? .orange : .gray)
                        }
                    }
                }
            }
            .padding(12).background(.black.opacity(0.7))
        }
        .foregroundStyle(.white)
    }

    @ViewBuilder private var panelView: some View {
        let s = model.snap
        ScrollView(.horizontal, showsIndicators: false) {
            HStack(spacing: 8) {
                switch panel {
                case "speed":
                    ForEach([0.5, 0.75, 1.0, 1.25, 1.5, 2.0], id: \.self) { v in
                        Button("\(v)×") { model.call { try $0.setSpeed(v: v) } }.buttonStyle(.bordered).tint(s.speed == v ? .orange : .gray)
                    }
                case "audio":
                    ForEach(s.audioTracks) { t in
                        Button(name(t)) { let id = t.id; model.call { try $0.selectAudio(id: id) } }.buttonStyle(.bordered).tint(s.activeAudio == t.id ? .orange : .gray)
                    }
                case "subs":
                    Button("Выкл") { model.call { try $0.selectSubtitle(id: nil) } }.buttonStyle(.bordered).tint(s.activeSubtitle == nil ? .orange : .gray)
                    ForEach(s.subtitleTracks) { t in
                        Button(name(t) + ((t.codec == "ass" || t.codec == "ssa") ? " · ASS" : "")) { let id = t.id; model.call { try $0.selectSubtitle(id: id) } }
                            .buttonStyle(.bordered).tint(s.activeSubtitle == t.id ? .orange : .gray)
                    }
                    Button("−0.5с") { let d = s.subDelay - 0.5; model.call { try $0.setSubtitleDelay(secs: d) } }.buttonStyle(.bordered)
                    Button("+0.5с") { let d = s.subDelay + 0.5; model.call { try $0.setSubtitleDelay(secs: d) } }.buttonStyle(.bordered)
                case "quality":
                    ForEach(s.qualityVariants, id: \.label) { q in
                        Button(q.label.allSatisfy(\.isNumber) ? "\(q.label)p" : q.label) { let l = q.label; model.call { try $0.selectQuality(label: l) } }
                            .buttonStyle(.bordered).tint(s.activeQuality == q.label ? .orange : .gray)
                    }
                    if s.videoTracks.count > 1 {
                        Button("HLS: авто") { model.call { try $0.selectVideoTrack(id: nil) } }.buttonStyle(.bordered)
                        ForEach(s.videoTracks) { t in
                            Button((t.height ?? 0) > 0 ? "\(t.height ?? 0)p" : "Видео \(t.id)") { let id = t.id; model.call { try $0.selectVideoTrack(id: id) } }
                                .buttonStyle(.bordered).tint(s.activeVideo == t.id ? .orange : .gray)
                        }
                    }
                case "shaders":
                    Button("Выкл") { model.call { try $0.setShaderProfile(id: nil) } }.buttonStyle(.bordered).tint(s.shaderProfile == nil ? .orange : .gray)
                    ForEach(model.profiles) { p in
                        Button(p.name.replacingOccurrences(of: "Anime4K · ", with: "")) { let id = p.id; model.call { try $0.setShaderProfile(id: id) } }
                            .buttonStyle(.bordered).tint(s.shaderProfile == p.id ? .orange : .gray)
                    }
                    if let e = s.shaderErrors.first { Text(e).font(.caption).foregroundStyle(.red) }
                default:
                    VStack(alignment: .leading, spacing: 2) {
                        Text("Видео: \(s.video.width ?? 0)×\(s.video.height ?? 0) \(s.video.codec ?? "")").font(.caption)
                        Text("Видеовыход: \(s.video.vo ?? "") \(s.video.gpuApi ?? "")").font(.caption)
                        Text("Декодирование: " + (s.hwdec.isHardware == true ? "аппаратное (\(s.hwdec.active ?? ""))" : "программное" + (s.hwdec.fallbackReason.map { " — \($0)" } ?? ""))).font(.caption)
                    }
                }
            }
        }
    }
}

// MARK: - Показ поверх SwiftUI-иерархии

enum PlayerPresenter {
    @MainActor
    static func present(_ request: PlayerLaunch, step: ((Int64, Int) async -> PlayerLaunch?)?, onWatched: ((Int64) -> Void)?) {
        guard var top = UIApplication.shared.connectedScenes.compactMap({ ($0 as? UIWindowScene)?.keyWindow }).first?.rootViewController else { return }
        while let p = top.presentedViewController { top = p }
        let model = PlayerModel(request, step: step, onWatched: onWatched)
        weak var host: UIViewController?
        let vc = UIHostingController(rootView: PlayerScreen(model: model) { host?.dismiss(animated: true) })
        host = vc
        vc.modalPresentationStyle = .fullScreen
        top.present(vc, animated: true)
    }
}
