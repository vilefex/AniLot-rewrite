-- AniLot ↔ mpv: автопропуск опенинга/эндинга (AniSkip) и сохранение позиции просмотра.
-- Параметры приходят через --script-opts=anilot-state=…,anilot-auto=1,anilot-op=a:b,…
local opts = { state = "", auto = "1", op = "", ed = "", recap = "" }
require("mp.options").read_options(opts, "anilot")

local function span(s)
    if not s or s == "" then return nil end
    local a, b = s:match("([%d%.]+):([%d%.]+)")
    if a and b then return { tonumber(a), tonumber(b) } end
    return nil
end

local spans = {
    { span(opts.recap), "Пропущен рекап" },
    { span(opts.op), "Пропущен опенинг" },
    { span(opts.ed), "Пропущен эндинг" },
}
local skipped = {}
local last_pos, duration = 0, 0

local function write_state()
    if opts.state == "" then return end
    local f = io.open(opts.state, "w")
    if f then
        f:write(string.format("%f %f\n", last_pos, duration))
        f:close()
    end
end

mp.observe_property("time-pos", "number", function(_, t)
    if not t then return end
    last_pos = t
    if opts.auto ~= "1" then return end
    for i, s in ipairs(spans) do
        local range = s[1]
        if range and not skipped[i] and t >= range[1] - 0.25 and t < range[2] - 0.5 then
            skipped[i] = true
            mp.osd_message(s[2], 2)
            mp.set_property_number("time-pos", range[2])
        end
    end
end)

mp.observe_property("duration", "number", function(_, d)
    if d then duration = d end
end)

mp.add_periodic_timer(5, write_state)
mp.register_event("shutdown", write_state)
