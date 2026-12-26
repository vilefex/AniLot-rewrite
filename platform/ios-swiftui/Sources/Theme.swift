import SwiftUI

/// Палитра desktop-версии (`crates/anilot-app/src/theme.rs`) — 1:1, включая светлую тему и любой акцент.
struct Palette {
    let bg: Color
    let surface: Color
    let surface2: Color
    let border: Color
    let text: Color
    let muted: Color
    let accent: Color
    let onAccent: Color
    let danger: Color
    let success: Color

    static func make(light: Bool, accent: Color) -> Palette {
        if light {
            return Palette(
                bg: Color(hex: 0xF4F4F7), surface: Color(hex: 0xFFFFFF), surface2: Color(hex: 0xEBEBF0),
                border: Color(hex: 0xD9D9E0), text: Color(hex: 0x16161A), muted: Color(hex: 0x6B6B78),
                accent: accent, onAccent: accent.onFill, danger: Color(hex: 0xD93644), success: Color(hex: 0x1E9E62)
            )
        }
        return Palette(
            bg: Color(hex: 0x0B0B0D), surface: Color(hex: 0x16161A), surface2: Color(hex: 0x22222A),
            border: Color(hex: 0x2E2E38), text: Color(hex: 0xF2F2F5), muted: Color(hex: 0x9A9AA6),
            accent: accent, onAccent: accent.onFill, danger: Color(hex: 0xFF5A5F), success: Color(hex: 0x4CD38A)
        )
    }
}

extension Color {
    /// Цвет текста на заливке этим цветом: акцентом может быть любой цвет, поэтому подбираем по яркости.
    var onFill: Color {
        var r: CGFloat = 0, g: CGFloat = 0, b: CGFloat = 0, a: CGFloat = 0
        UIColor(self).getRed(&r, green: &g, blue: &b, alpha: &a)
        func lin(_ v: CGFloat) -> CGFloat { v <= 0.03928 ? v / 12.92 : pow((v + 0.055) / 1.055, 2.4) }
        let luminance = 0.2126 * lin(r) + 0.7152 * lin(g) + 0.0722 * lin(b)
        return luminance > 0.22 ? Color(hex: 0x111111) : Color.white
    }

    /// `0xRRGGBB` выбранного цвета.
    var rgbHex: UInt32 {
        var r: CGFloat = 0, g: CGFloat = 0, b: CGFloat = 0, a: CGFloat = 0
        UIColor(self).getRed(&r, green: &g, blue: &b, alpha: &a)
        func byte(_ v: CGFloat) -> UInt32 { UInt32((min(max(v, 0), 1) * 255).rounded()) }
        return (byte(r) << 16) | (byte(g) << 8) | byte(b)
    }

    init(hex: UInt32) {
        self.init(
            red: Double((hex >> 16) & 0xFF) / 255,
            green: Double((hex >> 8) & 0xFF) / 255,
            blue: Double(hex & 0xFF) / 255
        )
    }
}

private struct PaletteKey: EnvironmentKey {
    static let defaultValue = Palette.make(light: false, accent: Color(hex: 0xFF8A1F))
}

extension EnvironmentValues {
    var pal: Palette {
        get { self[PaletteKey.self] }
        set { self[PaletteKey.self] = newValue }
    }
}

/// Карточка desktop-стиля: surface, скругление 16, рамка цвета border.
struct AniCard: ViewModifier {
    @Environment(\.pal) private var pal
    func body(content: Content) -> some View {
        content
            .background(pal.surface)
            .clipShape(RoundedRectangle(cornerRadius: 16))
            .overlay(RoundedRectangle(cornerRadius: 16).stroke(pal.border, lineWidth: 1))
    }
}

/// Кнопка desktop-стиля (`theme::button`): основная — акцентом, вторичная — surface2.
struct AniButtonStyle: ButtonStyle {
    @Environment(\.pal) private var pal
    @Environment(\.isEnabled) private var enabled
    var primary = true

    func makeBody(configuration: Configuration) -> some View {
        configuration.label
            .font(.subheadline.weight(.semibold))
            .lineLimit(1)
            .padding(.horizontal, 16)
            .frame(minHeight: 44)
            .foregroundStyle(enabled ? (primary ? pal.onAccent : pal.text) : pal.muted)
            .background(enabled ? (primary ? pal.accent : pal.surface2) : pal.surface2)
            .clipShape(RoundedRectangle(cornerRadius: 10))
            .opacity(configuration.isPressed ? 0.85 : 1)
    }
}

/// Чип (`theme::chip`): выбранный — акцентом.
struct Chip: View {
    @Environment(\.pal) private var pal
    let title: String
    var selected = false
    let action: () -> Void

    var body: some View {
        Button(action: action) {
            Text(title)
                .font(.subheadline)
                .padding(.horizontal, 12)
                .frame(height: 36)
                .foregroundStyle(selected ? pal.onAccent : pal.text)
                .background(selected ? pal.accent : pal.surface2, in: Capsule())
        }
        .buttonStyle(.plain)
    }
}

/// Озвучка: логотип студии, название и число просмотров (как в Anixart).
struct DubberChip: View {
    @Environment(\.pal) private var pal
    let dubber: Dubber
    var selected = false
    let action: () -> Void

    private var views: String {
        let n = dubber.viewCount ?? 0
        switch n {
        case 1_000_000...: return String(format: "%.1f млн", Double(n) / 1_000_000).replacingOccurrences(of: ".0 ", with: " ")
        case 10_000...: return "\(n / 1000) тыс."
        case 1_000...: return String(format: "%.1f тыс.", Double(n) / 1000).replacingOccurrences(of: ".0 ", with: " ")
        default: return "\(n)"
        }
    }

    var body: some View {
        let sub = selected ? pal.onAccent.opacity(0.75) : pal.muted
        Button(action: action) {
            HStack(spacing: 10) {
                ZStack {
                    Circle().fill(pal.surface)
                    if let icon = dubber.icon, !icon.isEmpty {
                        Poster(url: icon, thumb: false)
                    } else {
                        Text(String(dubber.name.prefix(1)).uppercased()).font(.system(size: 15, weight: .bold)).foregroundStyle(pal.muted)
                    }
                }
                .frame(width: 36, height: 36)
                .clipShape(Circle())
                VStack(alignment: .leading, spacing: 1) {
                    Text(dubber.name).font(.system(size: 14, weight: .semibold)).lineLimit(1)
                        .foregroundStyle(selected ? pal.onAccent : pal.text)
                    HStack(spacing: 3) {
                        Image(systemName: "eye").font(.system(size: 11))
                        Text(views).font(.system(size: 12))
                        if let eps = dubber.episodesCount, eps > 0 { Text("· \(eps) эп.").font(.system(size: 12)) }
                    }
                    .foregroundStyle(sub)
                }
            }
            .padding(.leading, 8).padding(.trailing, 12).padding(.vertical, 8)
            .background(selected ? pal.accent : pal.surface2, in: RoundedRectangle(cornerRadius: 14))
        }
        .buttonStyle(.plain)
    }
}

/// Строка меню «иконка · заголовок · подзаголовок · ›» (`nav_row` на desktop).
struct NavRow: View {
    @Environment(\.pal) private var pal
    let icon: String
    let title: String
    let subtitle: String
    let route: Route

    var body: some View {
        NavigationLink(value: route) {
            HStack(spacing: 14) {
                Image(systemName: icon).foregroundStyle(pal.accent).frame(width: 26)
                VStack(alignment: .leading, spacing: 2) {
                    Text(title).font(.body.weight(.semibold)).foregroundStyle(pal.text)
                    if !subtitle.isEmpty { Text(subtitle).font(.caption).foregroundStyle(pal.muted).multilineTextAlignment(.leading) }
                }
                Spacer()
                Image(systemName: "chevron.right").font(.footnote).foregroundStyle(pal.muted)
            }
            .padding(14)
            .modifier(AniCard())
        }
        .buttonStyle(.plain)
    }
}

/// Заголовок группы в акцентном цвете (`theme::section`).
struct GroupTitle: View {
    @Environment(\.pal) private var pal
    let text: String
    init(_ text: String) { self.text = text }
    var body: some View {
        Text(text).font(.subheadline.weight(.semibold)).foregroundStyle(pal.accent)
            .padding(.top, 16).padding(.bottom, 2)
    }
}

struct NoteText: View {
    @Environment(\.pal) private var pal
    let text: String
    init(_ text: String) { self.text = text }
    var body: some View {
        Text(text).font(.caption).foregroundStyle(pal.muted).fixedSize(horizontal: false, vertical: true)
    }
}

extension View {
    func aniCard() -> some View { modifier(AniCard()) }

    /// Фон экрана в цвет `bg` палитры desktop-версии.
    func aniScreen() -> some View { modifier(AniScreen()) }
}

struct AniScreen: ViewModifier {
    @Environment(\.pal) private var pal
    func body(content: Content) -> some View {
        content
            .background(pal.bg.ignoresSafeArea())
            .toolbarBackground(pal.bg, for: .navigationBar)
            .toolbarBackground(.visible, for: .navigationBar)
    }
}

// ───────── Форматирование (как format_* на desktop) ─────────

func formatSize(_ bytes: Int64) -> String {
    let f = ByteCountFormatter()
    f.countStyle = .file
    return f.string(fromByteCount: bytes)
}

func agoText(_ ts: Int64) -> String {
    guard ts > 0 else { return "" }
    let d = max(0, Int64(Date().timeIntervalSince1970) - ts)
    switch d {
    case ..<90: return "только что"
    case ..<3600: return "\(d / 60) мин назад"
    case ..<86400: return "\(d / 3600) ч назад"
    case ..<(86400 * 30): return "\(d / 86400) дн. назад"
    default: return dateText(ts)
    }
}

func dateText(_ ts: Int64) -> String {
    let f = DateFormatter()
    f.dateFormat = "dd.MM.yyyy"
    return f.string(from: Date(timeIntervalSince1970: TimeInterval(ts)))
}

func watchTimeText(_ seconds: Int64) -> String {
    let hours = seconds / 3600
    return hours >= 24 ? "\(hours / 24) д \(hours % 24) ч" : "\(hours) ч"
}

func clock(_ sec: Double) -> String {
    let t = max(0, Int(sec))
    return String(format: "%d:%02d", t / 60, t % 60)
}

/// Подпись «выпадающей» строки: название, текущее значение и стрелка. Используется как label у `Menu`.
struct DropdownLabel: View {
    let title: String
    let value: String
    @Environment(\.pal) private var pal

    var body: some View {
        HStack(spacing: 8) {
            Text(title).font(.body.weight(.semibold)).foregroundStyle(pal.text)
            Spacer()
            Text(value).font(.subheadline).foregroundStyle(pal.accent).lineLimit(1)
            Image(systemName: "chevron.up.chevron.down").font(.caption).foregroundStyle(pal.muted)
        }
        .padding(14).aniCard().contentShape(Rectangle())
    }
}

/// Настройка с одним вариантом из списка: нажатие по строке раскрывает список.
struct DropdownRow<Value: Hashable>: View {
    let title: String
    let selection: Value
    let options: [(Value, String)]
    let onSelect: (Value) -> Void

    var body: some View {
        Menu {
            Picker(title, selection: Binding(get: { selection }, set: onSelect)) {
                ForEach(options, id: \.0) { value, label in Text(label).tag(value) }
            }
        } label: {
            DropdownLabel(title: title, value: options.first { $0.0 == selection }?.1 ?? "\(selection)")
        }
    }
}
