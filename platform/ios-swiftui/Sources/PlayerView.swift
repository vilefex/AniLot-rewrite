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
    /// Приложение в фоне (видео отключено намеренно) — отдельно от временного отключения при повороте.
    private var inBackground = false
    /// Размер слоя изменился, а переподключить видеодорожку сразу было нельзя (идёт attach/detach или слой ещё не подключён).
    private var needsReconfigure = false
    private var resizeTask: Task<Void, Never>?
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
                   let snap = try? playerDecoder.decode(PSnapshot.self, from: data) { self.snap = snap }
            case "error":
                if (ev["will_retry"] as? Bool) != true { message = ev["message"] as? String }
            case "shader_error":
                message = ev["message"] as? String
            case "watched":
                // Номер серии берётся из события, а не из `current`: после перехода «текущая» уже другая;
                // повторно одна серия не отправляется.
                if let p = episodePosition, episodeRelease == nil || episodeRelease == current.releaseId,
                   watchedSent.insert("\(episodeRelease ?? current.releaseId)/\(episodeSource ?? current.sourceId)/\(p)").inserted {
                    onWatched?(p)
                }
            case "ended":
                // Конец устаревшей серии (событие пришло после перехода) не вызывает лишний переход.
                if (ev["next_episode"] as? Bool) == true,
                   episodePosition == nil || episodePosition == current.position,
                   episodeRelease == nil || episodeRelease == current.releaseId,
                   sessionId == 0 || sessionId != lastAutoNextSession {
                    if sessionId != 0 { lastAutoNextSession = sessionId }
                    Task { await stepEpisode(1) }
                }
            default: break
            }
        }
    }

    func open(_ req: PlayerLaunch) {
        guard !closed else { return }
        current = req
        let h = handle
        let r = req.ffi()
        Task.detached { [weak self] in
            do { try h.open(request: r) } catch { await MainActor.run { self?.message = "\(error)" } }
        }
    }

    /// Переход ±1 относительно серии, которая играет сейчас, а не относительно серии, с которой открыли плеер.
    func stepEpisode(_ delta: Int) async {
        guard !closed, !stepping, let step else { return }
        stepping = true
        defer { stepping = false }
        let from = current.position
        guard let next = await step(from, delta) else { if !closed { message = "Нет такой серии" }; return }
        // Пока шёл запрос, плеер могли закрыть или серия уже сменилась — устаревший результат не применяется.
        guard !closed, current.position == from else { return }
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
        inBackground = background
        wantVideo = !background
        if !background { attachFailed = false }
        syncSurface()
    }

    /// Размер вида изменился (поворот, split view). Контекст `moltenvk` в mpv читает `drawableSize` слоя ТОЛЬКО при реконфигурации
    /// видеовыхода (обработчика изменения размера в нём нет), поэтому после поворота mpv продолжал рисовать в прежнем размере.
    /// Раньше для этого слой полностью отключали (`detach`) и подключали заново: на время пересоздания Vulkan-цепочки (а при
    /// неподтверждённом отпускании — и всего mpv) экран оставался чёрным. Теперь слой остаётся подключённым, а у mpv только
    /// переподключается видеодорожка (`anilot_player_reconfigure_surface`): VO перенастраивается на том же слое.
    func surfaceResized() {
        resizeTask?.cancel()
        resizeTask = Task { [weak self] in
            try? await Task.sleep(nanoseconds: 250_000_000)   // дождаться конца анимации поворота
            guard !Task.isCancelled, let self else { return }
            self.reconfigureSurface()
        }
    }

    private func reconfigureSurface() {
        guard !closed else { return }
        // Слой сейчас не подключён или идёт другая операция: размер будет применён сразу после неё
        // (при подключении mpv читает актуальный размер сам, но поворот мог произойти уже во время attach).
        guard !inBackground, surfaceState == .attached, !surfaceBusy else { needsReconfigure = true; return }
        needsReconfigure = false
        surfaceBusy = true
        let id = playerId
        surfaceQueue.async { [weak self] in
            _ = anilot_player_reconfigure_surface(id)
            Task { @MainActor in self?.reconfigureFinished() }
        }
    }

    private func reconfigureFinished() {
        surfaceBusy = false
        if closed { return }
        if needsReconfigure { reconfigureSurface() } else { syncSurface() }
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
        // Поворот случился, пока слой подключался: mpv мог прочитать ещё старый размер.
        if ok, needsReconfigure { reconfigureSurface() }
    }

    private func detachFinished(_ confirmed: Bool) {
        surfaceBusy = false
        if closed { return }
        surfaceState = confirmed ? .detached : .stuck   // .stuck: слой остаётся у модели до close()
        syncSurface()
    }

    /// Идемпотентно. Слои освобождаются только после того, как Rust завершил `close()` (потоки остановлены, mpv уничтожен).
    func close() {
        guard !closed else { return }
        closed = true
        poller?.cancel()
        resizeTask?.cancel()
        let h = handle
        // Замыкание САМО удерживает всё, что может использовать mpv: PlayerModel (и слабая ссылка `self`) может быть уничтожен
        // раньше, чем завершится `mpv_terminate_destroy`, и вместе с моделью исчез бы CAMetalLayer.
        let held = LayerHold(([layer, nextLayer].compactMap { $0 }) + retainedLayers)
        // Остановка потоков и mpv_terminate_destroy — вне главного потока; `close()` ждёт уже идущие attach/detach.
        Task.detached { [weak self] in
            h.shutdown()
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
    /// Размер вида изменился после первого подключения (поворот).
    var onResize: (() -> Void)?
    private var configured = false
    private var lastBounds = CGSize.zero
    /// Слой передаётся модели (и подключается к mpv) только когда размер вида перестал меняться: при показе плеера на iPhone
    /// экран ещё поворачивается в альбомную ориентацию, и mpv иначе прочитал бы размер посреди анимации.
    private var readyWork: DispatchWorkItem?
    private var readyDelivered = false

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
            l.contentsGravity = .resize
            // MoltenVK-бэкенд MPVKit рисует в SDR bgra8: режим EDR/HDR слоя не включаем, чтобы не получить несовпадение цветового пространства.
            if #available(iOS 16.0, *) { l.wantsExtendedDynamicRangeContent = false }
        }
        updateDrawableSize()
        scheduleReady()
    }

    override func willMove(toWindow newWindow: UIWindow?) {
        super.willMove(toWindow: newWindow)
        if newWindow == nil { readyWork?.cancel() }
    }

    private func scheduleReady() {
        readyWork?.cancel()
        guard window != nil else { return }
        let work = DispatchWorkItem { [weak self] in
            guard let self, self.window != nil, self.bounds.width > 1, self.bounds.height > 1 else { return }
            self.updateDrawableSize()
            self.readyDelivered = true
            self.onReady?(self.metal)   // модель сама отсеивает повторную передачу того же слоя
        }
        readyWork = work
        // Первый раз ждём окончания возможного поворота; если слой уже передавался (повторный didMoveToWindow) — без задержки.
        DispatchQueue.main.asyncAfter(deadline: .now() + (readyDelivered ? 0 : 0.3), execute: work)
    }

    override func layoutSubviews() {
        super.layoutSubviews()
        updateDrawableSize()
        let size = bounds.size
        if !readyDelivered {
            // Размер ещё устаканивается (поворот при показе): откладываем подключение, поворот не считаем изменением размера.
            if window != nil { scheduleReady() }
        } else if lastBounds != .zero, lastBounds != size, size.width > 1, size.height > 1 {
            onResize?()
        }
        if size.width > 1, size.height > 1 { lastBounds = size }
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
        v.onResize = { Task { @MainActor in coordinator.model?.surfaceResized() } }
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
    // Тапы разбираем сами: пара `onTapGesture(count: 2)` + `onTapGesture` заставляет SwiftUI ждать, не будет ли второго
    // касания, и панель появлялась с задержкой в пару секунд.
    @State private var lastTapAt = Date.distantPast
    @State private var lastTapSide = -1
    @State private var pendingHide: DispatchWorkItem?
    @State private var settingsOpen = false
    @State private var settingsPage = ""
    @State private var seeking: Double?
    private let timer = Timer.publish(every: 0.5, on: .main, in: .common).autoconnect()

    var body: some View {
        ZStack {
            Color.black.ignoresSafeArea()
            MPVSurface(model: model).ignoresSafeArea()
            gestureLayer
            skipButton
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
            if controls, model.snap.playing, !settingsOpen, Date().timeIntervalSince(lastTouch) > 3.5 { withAnimation { controls = false } }
        }
        // Без GPU в фоне: видеовыход отключается и подтверждается (звук продолжает играть), при возврате тот же/новый слой
        // подключается снова. Пауза/воспроизведение не трогаются: выбор пользователя сохраняется.
        .onChange(of: phase) { p in model.scenePhaseChanged(p == .background) }
    }

    private func poke() { controls = true; lastTouch = Date() }

    /// Один тап: скрытая панель появляется сразу, видимая — прячется после окна двойного тапа (0,3 с), чтобы двойной тап
    /// (±10 с) не мигал панелью. Второй тап в той же половине экрана — перемотка.
    private func handleTap(side: Int) {
        let now = Date()
        if side == lastTapSide, now.timeIntervalSince(lastTapAt) < 0.3 {
            pendingHide?.cancel(); pendingHide = nil
            lastTapAt = .distantPast; lastTapSide = -1
            model.call { try $0.seekRelative(delta: side == 0 ? -10 : 10, mode: "default") }
            poke()
            return
        }
        lastTapAt = now; lastTapSide = side
        pendingHide?.cancel(); pendingHide = nil
        if !controls {
            withAnimation(.easeOut(duration: 0.15)) { poke() }
            return
        }
        let work = DispatchWorkItem { withAnimation { controls = false } }
        pendingHide = work
        DispatchQueue.main.asyncAfter(deadline: .now() + 0.3, execute: work)
    }

    /// Жесты: тап — показать/скрыть, двойной тап — ±10 с, вертикальный свайп справа — громкость, слева — яркость.
    private var gestureLayer: some View {
        HStack(spacing: 0) {
            ForEach(0..<2, id: \.self) { side in
                Color.clear.contentShape(Rectangle())
                    .onTapGesture { handleTap(side: side) }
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

    // MARK: Управление (как в обычных плеерах: минимум на экране, всё остальное — в «Настройках»)

    private var overlay: some View {
        ZStack {
            VStack(spacing: 0) {
                topBar
                Spacer(minLength: 0)
                bottomBar
            }
            if !(model.snap.state == "Loading" || model.snap.state == "Buffering") { centerControls }
            if settingsOpen { settingsOverlay }
        }
        .foregroundStyle(.white)
    }

    private var topBar: some View {
        HStack(spacing: 14) {
            Button { dismiss() } label: { Image(systemName: "chevron.left").font(.title3.weight(.semibold)).frame(width: 36, height: 36) }
            Text(model.current.title).lineLimit(1).font(.subheadline.weight(.medium))
            Spacer()
            Button {
                poke()
                withAnimation(.easeOut(duration: 0.2)) { settingsPage = ""; settingsOpen.toggle() }
            } label: { Image(systemName: "gearshape.fill").font(.title3).frame(width: 36, height: 36) }
        }
        .padding(.horizontal, 16).padding(.vertical, 8)
        .background(LinearGradient(colors: [.black.opacity(0.7), .clear], startPoint: .top, endPoint: .bottom).ignoresSafeArea(edges: .top))
    }

    private var centerControls: some View {
        HStack(spacing: 34) {
            Button { Task { await model.stepEpisode(-1) }; poke() } label: { Image(systemName: "backward.end.fill").font(.title2) }
            Button { model.call { try $0.seekRelative(delta: -10, mode: "default") }; poke() } label: { Image(systemName: "gobackward.10").font(.title) }
            Button { model.call { try $0.togglePause() }; poke() } label: {
                Image(systemName: model.snap.playing ? "pause.fill" : "play.fill").font(.system(size: 40)).frame(width: 64, height: 64)
            }
            Button { model.call { try $0.seekRelative(delta: 10, mode: "default") }; poke() } label: { Image(systemName: "goforward.10").font(.title) }
            Button { Task { await model.stepEpisode(1) }; poke() } label: { Image(systemName: "forward.end.fill").font(.title2) }
        }
    }

    private var bottomBar: some View {
        VStack(spacing: 2) {
            Slider(value: Binding(get: { seeking ?? model.snap.progress }, set: { seeking = $0; poke() }), in: 0...1) { editing in
                if !editing, let f = seeking { let t = f * model.snap.duration; model.call { try $0.seek(secs: t, mode: "default") }; seeking = nil }
            }.tint(.orange)
            HStack {
                Text(fmt(model.snap.position))
                Spacer()
                if model.snap.state == "Buffering" { Text("буфер \(Int(model.snap.bufferingPercent))%").foregroundStyle(.gray) }
                Spacer()
                Text(fmt(model.snap.duration))
            }
            .font(.caption.monospacedDigit())
        }
        .padding(.horizontal, 20).padding(.top, 14).padding(.bottom, 6)
        .background(LinearGradient(colors: [.clear, .black.opacity(0.7)], startPoint: .top, endPoint: .bottom).ignoresSafeArea(edges: .bottom))
    }

    /// «Пропустить опенинг» — поверх видео, даже когда остальное управление скрыто.
    @ViewBuilder private var skipButton: some View {
        if let seg = model.snap.skip.active, !settingsOpen {
            VStack { Spacer()
                HStack { Spacer()
                    Button(seg.kind == "Opening" ? "Пропустить опенинг" : seg.kind == "Ending" ? "Пропустить эндинг" : "Пропустить рекап") {
                        model.call { try $0.skipCurrent() }
                    }.buttonStyle(.borderedProminent).tint(.orange)
                }
                .padding(.trailing, 20).padding(.bottom, controls ? 84 : 28)
            }
        }
    }

    // MARK: Панель «Настройки»

    private var settingsOverlay: some View {
        GeometryReader { geo in
            ZStack(alignment: .trailing) {
                Color.black.opacity(0.35).ignoresSafeArea()
                    .onTapGesture { withAnimation(.easeOut(duration: 0.2)) { settingsOpen = false } }
                settingsPanel
                    .frame(width: min(max(geo.size.width * 0.6, 280), 360))
                    .transition(.move(edge: .trailing))
            }
        }
    }

    private var settingsTitle: String {
        switch settingsPage {
        case "speed": return "Скорость"
        case "audio": return "Аудио"
        case "subs": return "Субтитры"
        case "quality": return "Качество"
        case "shaders": return "Шейдеры"
        case "info": return "Информация"
        default: return "Настройки"
        }
    }

    private var settingsPanel: some View {
        VStack(spacing: 0) {
            HStack(spacing: 10) {
                if !settingsPage.isEmpty {
                    Button { settingsPage = "" } label: { Image(systemName: "chevron.left").frame(width: 32, height: 32) }
                }
                Text(settingsTitle).font(.headline)
                Spacer()
                Button { withAnimation(.easeOut(duration: 0.2)) { settingsOpen = false } } label: { Image(systemName: "xmark").frame(width: 32, height: 32) }
            }
            .padding(.horizontal, 14).padding(.vertical, 10)
            Divider().overlay(Color.white.opacity(0.15))
            ScrollView { VStack(spacing: 0) { settingsContent }.padding(.bottom, 12) }
        }
        .foregroundStyle(.white)
        .background(Color(white: 0.08).opacity(0.97).ignoresSafeArea())
    }

    private func menuRow(_ title: String, _ value: String, _ action: @escaping () -> Void) -> some View {
        Button(action: action) {
            HStack {
                Text(title)
                Spacer()
                Text(value).foregroundStyle(.gray).lineLimit(1)
                Image(systemName: "chevron.right").font(.caption).foregroundStyle(.gray)
            }
            .padding(.horizontal, 16).padding(.vertical, 13).contentShape(Rectangle())
        }
        .buttonStyle(.plain)
    }

    private func optionRow(_ label: String, _ selected: Bool, _ action: @escaping () -> Void) -> some View {
        Button { action(); poke() } label: {
            HStack {
                Text(label).multilineTextAlignment(.leading)
                Spacer()
                if selected { Image(systemName: "checkmark").foregroundStyle(.orange) }
            }
            .padding(.horizontal, 16).padding(.vertical, 12).contentShape(Rectangle())
        }
        .buttonStyle(.plain)
    }

    private func trackName(_ tracks: [PTrack], _ id: Int64?) -> String {
        guard let id, let t = tracks.first(where: { $0.id == id }) else { return "Выкл" }
        return name(t)
    }

    @ViewBuilder private var settingsContent: some View {
        let s = model.snap
        switch settingsPage {
        case "speed":
            ForEach([0.5, 0.75, 1.0, 1.25, 1.5, 2.0], id: \.self) { v in
                optionRow(String(format: "%g×", v), abs(s.speed - v) < 0.01) { model.call { try $0.setSpeed(v: v) } }
            }
        case "audio":
            if s.audioTracks.isEmpty { Text("Дорожки появятся после загрузки").foregroundStyle(.gray).padding(16) }
            ForEach(s.audioTracks) { t in
                optionRow(name(t), s.activeAudio == t.id) { let id = t.id; model.call { try $0.selectAudio(id: id) } }
            }
        case "subs":
            optionRow("Выкл", s.activeSubtitle == nil) { model.call { try $0.selectSubtitle(id: nil) } }
            ForEach(s.subtitleTracks) { t in
                optionRow(name(t) + ((t.codec == "ass" || t.codec == "ssa") ? " · ASS" : ""), s.activeSubtitle == t.id) { let id = t.id; model.call { try $0.selectSubtitle(id: id) } }
            }
            HStack {
                Text(String(format: "Задержка %+.1f с", s.subDelay))
                Spacer()
                Button("−0.5") { let d = s.subDelay - 0.5; model.call { try $0.setSubtitleDelay(secs: d) } }.buttonStyle(.bordered).tint(.gray)
                Button("+0.5") { let d = s.subDelay + 0.5; model.call { try $0.setSubtitleDelay(secs: d) } }.buttonStyle(.bordered).tint(.gray)
            }.padding(.horizontal, 16).padding(.vertical, 8)
        case "quality":
            ForEach(s.qualityVariants, id: \.label) { q in
                optionRow(q.label.allSatisfy(\.isNumber) ? "\(q.label)p" : q.label, s.activeQuality == q.label) { let l = q.label; model.call { try $0.selectQuality(label: l) } }
            }
            if s.videoTracks.count > 1 {
                optionRow("HLS: авто", s.activeVideo == nil) { model.call { try $0.selectVideoTrack(id: nil) } }
                ForEach(s.videoTracks) { t in
                    optionRow((t.height ?? 0) > 0 ? "\(t.height ?? 0)p" : "Видео \(t.id)", s.activeVideo == t.id) { let id = t.id; model.call { try $0.selectVideoTrack(id: id) } }
                }
            }
            if s.qualityVariants.isEmpty && s.videoTracks.count <= 1 { Text("Других вариантов качества нет").foregroundStyle(.gray).padding(16) }
        case "shaders":
            optionRow("Выкл", s.shaderProfile == nil) { model.call { try $0.setShaderProfile(id: nil) } }
            ForEach(model.profiles) { p in
                optionRow(p.name.replacingOccurrences(of: "Anime4K · ", with: ""), s.shaderProfile == p.id) { let id = p.id; model.call { try $0.setShaderProfile(id: id) } }
            }
            if model.profiles.contains(where: { $0.id == s.shaderProfile && $0.weight == "Heavy" }) {
                Text("Тяжёлый профиль: на телефоне возможны пропуски кадров — выберите «Fast».").font(.caption).foregroundStyle(.orange).padding(16)
            }
            if let e = s.shaderErrors.first { Text(e).font(.caption).foregroundStyle(.red).padding(16) }
        case "info":
            VStack(alignment: .leading, spacing: 6) {
                Text("Видео: \(s.video.width ?? 0)×\(s.video.height ?? 0) \(s.video.codec ?? "")")
                Text("Видеовыход: \(s.video.vo ?? "") \(s.video.gpuApi ?? "")")
                Text("Декодирование: " + (s.hwdec.isHardware == true ? "аппаратное (\(s.hwdec.active ?? ""))" : "программное" + (s.hwdec.fallbackReason.map { " — \($0)" } ?? "")))
            }
            .font(.footnote).frame(maxWidth: .infinity, alignment: .leading).padding(16)
        default:
            menuRow("Скорость", String(format: "%g×", s.speed)) { settingsPage = "speed" }
            menuRow("Аудио", trackName(s.audioTracks, s.activeAudio)) { settingsPage = "audio" }
            menuRow("Субтитры", trackName(s.subtitleTracks, s.activeSubtitle)) { settingsPage = "subs" }
            menuRow("Качество", s.activeQuality.isEmpty ? "Авто" : (s.activeQuality.allSatisfy(\.isNumber) ? "\(s.activeQuality)p" : s.activeQuality)) { settingsPage = "quality" }
            menuRow("Шейдеры", model.profiles.first(where: { $0.id == s.shaderProfile })?.name.replacingOccurrences(of: "Anime4K · ", with: "") ?? "Выкл") { settingsPage = "shaders" }
            HStack {
                Text("Покадрово")
                Spacer()
                Button { model.call { try $0.frameStep(forward: false) }; poke() } label: { Image(systemName: "backward.frame.fill") }.buttonStyle(.bordered).tint(.gray)
                Button { model.call { try $0.frameStep(forward: true) }; poke() } label: { Image(systemName: "forward.frame.fill") }.buttonStyle(.bordered).tint(.gray)
            }.padding(.horizontal, 16).padding(.vertical, 8)
            menuRow("Информация", s.hwdec.isHardware == true ? "HW" : "SW") { settingsPage = "info" }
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
        let vc = PlayerHostingController(rootView: PlayerScreen(model: model) { host?.dismiss(animated: true) })
        host = vc
        vc.modalPresentationStyle = .fullScreen
        top.present(vc, animated: true) { vc.setNeedsUpdateOfSupportedInterfaceOrientations() }
    }
}

/// Контроллер плеера. На iPhone видео смотрят только в альбомной ориентации: экран плеера сам разворачивается при показе и
/// возвращается обратно при закрытии, а смена размера слоя во время просмотра (самая хрупкая часть Vulkan/MoltenVK) не нужна.
/// Переворот влево ↔ вправо размер не меняет. На iPad поворот свободный — его обрабатывает `surfaceResized`.
/// Чтобы вернуть портретный режим на iPhone, поставьте `lockLandscapeOnPhone = false`.
final class PlayerHostingController: UIHostingController<PlayerScreen> {
    static let lockLandscapeOnPhone = true

    override var supportedInterfaceOrientations: UIInterfaceOrientationMask {
        UIDevice.current.userInterfaceIdiom == .phone && Self.lockLandscapeOnPhone ? .landscape : .allButUpsideDown
    }
    override var preferredInterfaceOrientationForPresentation: UIInterfaceOrientation {
        UIDevice.current.userInterfaceIdiom == .phone && Self.lockLandscapeOnPhone ? .landscapeRight : .portrait
    }
    override var shouldAutorotate: Bool { true }
    override var prefersHomeIndicatorAutoHidden: Bool { true }
}
