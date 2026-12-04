// C-адаптеры видеоповерхности (Rust: platform/ffi/src/native_surface.rs).
// Указатель на CAMetalLayer не проходит через UniFFI — только через эти две функции.
#include <stdbool.h>
#include <stdint.h>

bool anilot_player_attach_surface(uint64_t player_id, void *metal_layer);
void anilot_player_detach_surface(uint64_t player_id);
