// C-адаптеры видеоповерхности (Rust: platform/ffi/src/native_surface.rs).
// Указатель на CAMetalLayer не проходит через UniFFI — только через эти две функции.
// Rust НЕ удерживает слой: владелец (PlayerModel) держит CAMetalLayer сильной ссылкой, пока mpv может им пользоваться.
#include <stdbool.h>
#include <stdint.h>

bool anilot_player_attach_surface(uint64_t player_id, void *metal_layer);
// true — mpv подтвердил, что слой больше не используется (его можно освобождать); false — не подтверждено, слой держать до close().
// Блокирует до подтверждения (до ~2 с): вызывать не с главного потока.
bool anilot_player_detach_surface(uint64_t player_id);
// Поворот / смена размера слоя: переподключает видеодорожку, не отпуская слой (mpv заново читает drawableSize).
// Блокирует на время команд mpv: вызывать не с главного потока.
bool anilot_player_reconfigure_surface(uint64_t player_id);
