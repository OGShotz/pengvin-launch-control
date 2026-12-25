-- launch_control.luau 2.0: launch control for cars (GTA VI 1.0.2.1, offline story mode). Ours.
--
-- Stopped, hold the handbrake + brake + gas for a moment: it arms and locks the revs at your launch rpm.
-- D-pad right / left (or the right / left arrow key) moves that rpm 1,000 at a time, from just
-- above idle up to the redline. Each car keeps its own. Once armed the brake can be let go.
-- Let go of the handbrake to launch: the clutch bites, and the gas is eased while the tyres spin, until second gear.
-- The handbrake + gas alone (free revs) and brake + gas (burnout) work as before.
--
-- The revs themselves are held by the engine part (LaunchControl.asi on Windows, built in on Linux).

---------------------------------------------------------------- settings
local LAUNCH_SHARE = 0.55   -- a new car's launch rpm, as a share of the way from idle to redline
local RPM_STEP = 1000       -- what one press changes; it stops at whole thousands, just above idle and at the redline
local ARM_SECONDS = 0.4     -- hold all three this long
local SLIP_OK = 0.10        -- wheelspin allowed before the gas is eased (0.10 = 10%)
local MIN_GAS = 0.35        -- the gas is never eased below this share
local SHOW_NOTICES = true   -- 0-60 and quarter mile messages

---------------------------------------------------------------- the launch itself (no game calls in here)
local MPH60, QUARTER = 26.8224, 402.336
local BITE, FADE = 0.18, 0.32 -- seconds the clutch keeps the revs up after the launch, and lets them go
local Core = {}
function Core.new(want: number?, ratio: number?): any
    return {
        state = "off", idle = 800, red = 6500, want = want, ratio = ratio, hold = 0, rev = 0, t = 0,
        dir = 0, rep = 0, seek = false, steady = 0, steadyR = 1, steadyV = 0, timing = false,
    }
end
function Core.target(c: any): number
    local want = c.want or math.floor((c.idle + LAUNCH_SHARE * (c.red - c.idle)) / RPM_STEP + 0.5) * RPM_STEP
    return math.clamp(want, c.idle + 200, c.red)
end
-- The first press counts at once, holding it repeats.
function Core.adjust(c: any, dt: number, dir: number)
    if dir ~= c.dir then
        c.dir, c.rep = dir, 0.5
    elseif dir ~= 0 then
        c.rep -= dt
        if c.rep > 0 then return end
        c.rep += 0.25
    end
    if dir == 0 then return end
    local now = Core.target(c)
    -- to the next whole step, also from the uneven ends
    local at = if dir > 0 then math.floor(now / RPM_STEP + 1.001) else math.ceil(now / RPM_STEP - 1.001)
    c.want = at * RPM_STEP
    c.want = Core.target(c)
    c.changed = true
end
-- First gear: revs / speed holds steady when the car pulls away without wheelspin. The first steady stretch
-- after a stop is first gear. One odd reading (a spun start, a pull-away in second) can't replace a good one.
function Core.learn(c: any, dt: number, rpm: number, speed: number)
    if speed < 0.6 then c.seek, c.steady = true, 0 return end
    if not c.seek or speed < 3 then return end
    if speed > 25 then c.seek = false return end
    local r = rpm / speed
    if c.steady == 0 or math.abs(r / c.steadyR - 1) > 0.03 then
        c.steady, c.steadyR, c.steadyV = dt, r, speed
        return
    end
    c.steady += dt
    if c.steady < 0.35 or speed - c.steadyV < 0.8 then return end
    c.seek = false
    if c.ratio == nil then
        c.ratio = r
    elseif r > c.ratio * 0.8 and r < c.ratio * 1.25 then
        c.ratio += (r - c.ratio) * (if r < c.ratio then 0.6 else 0.2)
        c.odd = nil
    elseif c.odd and math.abs(r / c.odd - 1) < 0.08 then
        c.ratio, c.odd = r, nil
    else
        c.odd = r
        return
    end
    c.learned = true
end
-- One step. Returns what the engine must do now ("hold" with c.rev, "run" with c.gas and c.floor, or nil),
-- and an event name or nil.
-- i: rpm, speed, gear, gas, brake, handbrake, steer, dir (-1, 0, 1)
function Core.step(c: any, dt: number, i: any): (string?, string?)
    local rpm, speed, gas, brake, handbrake = i.rpm, i.speed, i.gas, i.brake, i.handbrake
    if c.state ~= "launch" or c.t > BITE + FADE then Core.learn(c, dt, rpm, speed) end
    local event: string? = nil
    -- the clock runs on after the launch phase is over
    if c.timing then
        c.clock += dt
        c.dist += speed * dt
        if gas < 0.5 or brake > 0.3 or handbrake or c.clock > 40 then
            c.timing = false
        elseif not c.sixty and speed >= MPH60 then
            c.sixty = c.clock
            event = "sixty"
        elseif c.dist >= QUARTER then
            c.quarter, c.trap = c.clock, speed
            c.timing = false
            event = "quarter"
        end
    end
    if c.state == "off" then
        if handbrake and brake > 0.5 and gas > 0.5 and speed < 0.6 and math.abs(i.steer) < 0.35 then
            c.hold += dt
            if c.hold >= ARM_SECONDS then
                c.state, c.timing, c.rev, c.dir, c.rep = "armed", false, rpm, i.dir, 0.5
                return "hold", "armed"
            end
        else
            c.hold = 0
        end
        return nil, event
    elseif c.state == "armed" then
        if gas < 0.5 or speed > 2.5 then
            c.state, c.hold = "off", 0
            return nil, "cancelled"
        end
        Core.adjust(c, dt, i.dir)
        if not handbrake and brake <= 0.5 then
            c.state, c.t, c.gas, c.floor = "launch", 0, gas, c.rev
            c.timing, c.clock, c.dist, c.sixty, c.quarter = true, 0, 0, nil, nil
            return "run", "launch"
        end
        -- up and down as quickly as an engine revs, then dead still
        c.rev += math.clamp(Core.target(c) - c.rev, -6000 * dt, 9000 * dt)
        return "hold", nil
    end
    -- launching
    c.t += dt
    if gas < 0.3 or brake > 0.3 or handbrake or c.t > 7 or (i.gear > 1 and c.t > 0.1) then
        c.state, c.hold = "off", 0
        return nil, event or "over"
    end
    local duty = 1
    if c.ratio then
        local slip = rpm / math.max(speed, 3) / c.ratio - 1
        duty = math.clamp(1 - (slip - SLIP_OK) * 2.5, if speed < 3 then 0.6 else MIN_GAS, 1)
    else
        duty = math.min(0.65 + c.t * 0.35, 1) -- first gear not known yet: just feed it in
        if duty >= 1 then
            c.state, c.hold = "off", 0
            return nil, event or "over"
        end
    end
    local target = Core.target(c)
    if rpm < target * 0.6 then duty = 1 end -- never let it bog down
    c.gas = gas * duty
    -- the clutch slips for a moment instead of dragging the revs down at once
    local u = math.clamp((c.t - BITE) / FADE, 0, 1)
    local top = math.min(c.rev, c.red * 0.95)
    c.floor = if u >= 1 then 0 else top - (top - c.idle) * u * u * (3 - 2 * u)
    return "run", event
end

---------------------------------------------------------------- the game
local N, input, ui = vise.native, vise.input, vise.ui
local HANDBRAKE = 0x65D24C98 -- INPUT_VEH_HANDBRAKE
-- the game's own left and right on the D-pad, held off while the revs are held
local DPAD = { 0xAD7FCC5B, 0x1AF81D9E, 0xA65EBAB4, 0x65F9EC5B, 0x82A9B758, 0xDEB34313 }
local function read(...): any
    local ok, a = pcall(N.call, ...)
    return if ok then a else nil
end
local function log(s: string) vise.log("[launch] " .. s) end
local function say(text: string, seconds: number)
    if not SHOW_NOTICES then return end
    pcall(function() (vise :: any).gameui.notice("tip", "Launch control", text, nil, seconds) end)
end
local function comma(n: number): string
    local s = tostring(math.floor(n + 0.5))
    return if #s > 3 then s:sub(1, -4) .. "," .. s:sub(-3) else s
end

-- the engine part answers while it is asked: "ok <idle> <redline> <rpm> <gear>", or a word why not
local answer: { string }? = nil
vise.events.on("launch.car", function(what: any)
    answer = if type(what) == "string" then what:split(" ") else nil
end)
local function engine(order: string): (string, any)
    answer = nil
    vise.events.emit("launch.engine", order)
    local a: any = answer
    if a == nil then return "missing", nil end
    if a[1] ~= "ok" then return a[1], nil end
    local idle, red, rpm, gear = tonumber(a[2]), tonumber(a[3]), tonumber(a[4]), tonumber(a[5])
    if not (idle and red and rpm and gear) then return "missing", nil end
    return "ok", { idle = idle, red = red, rpm = rpm, gear = gear }
end

local car: string?, key: string, id: string, isCar = nil, "", "", false
local core = Core.new()
local lookAt, now, held = 0, 0, false
local hud: any = nil
local told: { [string]: boolean } = {}
local function save()
    if key == "" then return end
    if core.want then pcall(vise.storage.set, "rpm_" .. key, tostring(core.want)) end
    if core.ratio then pcall(vise.storage.set, "ratio_" .. key, string.format("%.2f", core.ratio)) end
    core.changed = false
end
local function stored(name: string): number?
    local ok, v = pcall(vise.storage.get, name .. key)
    return if ok then tonumber(v) else nil
end
-- the arrow keys belong to the rpm only while the revs are held
local function hold(on: boolean)
    if held == on then return end
    held = on
    if input.block_game_key then
        pcall(input.block_game_key, "LEFT", on)
        pcall(input.block_game_key, "RIGHT", on)
    end
    if not on then
        hud = nil
        if core.changed then save() end
    end
end
local function look()
    local ped = read("PLAYER::PLAYER_PED_ID", "->h")
    local c = if type(ped) == "string" and N.handle_valid(ped) then read("PED::GET_VEHICLE_PED_IS_USING", "h,b->h", ped, false) else nil
    if type(c) ~= "string" or not N.handle_valid(c) or read("0x8F49AC9944BF22DD", "h,i32->h", c, -1) ~= ped then c = nil end
    if c == car then return end
    hold(false)
    if car then engine("free") end
    car, key, isCar = c, "", false
    if not c then core = Core.new() return end
    id = c:gsub(".", function(b) return string.format("%02x", b:byte()) end)
    local model = read("ENTITY::GET_ENTITY_MODEL", "h->u64", c)
    key = tostring(model)
    isCar = read("VEHICLE::IS_THIS_MODEL_A_CAR", "u64->b", model) == true
    core = Core.new(stored("rpm_"), stored("ratio_"))
    log((if isCar then "in the car " else "in something that isn't a car: ") .. key)
end

local function best(name: string, t: number): string
    local old = stored(name)
    if old == nil or t < old then
        pcall(vise.storage.set, name .. key, string.format("%.2f", t))
        return if old then "New best, was " .. string.format("%.2f", old) else "First time"
    end
    return "Best " .. string.format("%.2f", old)
end

vise.on_tick(function(dt: number)
    if type(dt) ~= "number" or dt <= 0 or dt > 0.5 or not N.available() then return end
    now += dt
    if now >= lookAt then
        lookAt = now + 0.5
        look()
    end
    if not car or not isCar or not N.handle_valid(car) then hold(false) return end
    local speed = read("ENTITY::GET_ENTITY_SPEED", "h->f32", car)
    if type(speed) ~= "number" then return end
    local word, e = engine("look " .. id)
    if not e then
        hold(false)
        if core.state ~= "off" then core = Core.new(core.want, core.ratio) end
        local why = if word == "missing" then "the engine part isn't loaded" elseif word == "busy" then "Kerosene's drivetrain has this car"
            elseif word == "off" then "another gearbox mod or game version is in the way" else nil
        if why and not told[word] then
            told[word] = true
            log("can't hold the revs: " .. why)
        end
        return
    end
    core.idle, core.red = e.idle, e.red
    local gas = if input.is_down("W") then 1 else (input.pad_axis("RT") or 0)
    local brake = if input.is_down("S") then 1 else (input.pad_axis("LT") or 0)
    local dir = 0
    if input.is_down("RIGHT") or input.pad_is_down("DPAD_RIGHT") then dir += 1 end
    if input.is_down("LEFT") or input.pad_is_down("DPAD_LEFT") then dir -= 1 end
    local order, event = Core.step(core, dt, {
        rpm = e.rpm, speed = speed, gear = e.gear, gas = gas, brake = brake, dir = dir, steer = input.pad_axis("LX") or 0,
        handbrake = (speed < 4 or core.state ~= "off" or core.timing) and read("PAD::IS_CONTROL_PRESSED", "i32,u32->b", 0, HANDBRAKE) == true,
    })
    if order == "hold" then
        engine(string.format("hold %s %.1f", id, core.rev))
        hold(true)
        for _, hash in DPAD do pcall(N.call, "PAD::DISABLE_CONTROL_ACTION", "i32,u32,b->", 0, hash, true) end
        hud = { rpm = e.rpm, want = Core.target(core), idle = e.idle, red = e.red }
    else
        if order == "run" then
            engine(string.format("run %s %.3f %.1f", id, core.gas, core.floor))
        elseif event == "cancelled" then
            engine("free")
        end
        hold(false)
    end
    if core.learned then
        core.learned = false
        log(string.format("first gear of %s: %.1f", key, core.ratio))
        save()
    end
    if event == "armed" then
        log(string.format("armed: %s, idle %.0f, redline %.0f, launch at %.0f, first gear %s", key, e.idle, e.red, Core.target(core), tostring(core.ratio)))
    elseif event == "launch" then
        log(string.format("launch from %.0f rpm, set to %.0f", e.rpm, Core.target(core)))
    elseif event == "over" then
        log(string.format("over after %.1f s at %.1f m/s", core.t, speed))
    elseif event == "sixty" then
        local note = best("sixty_", core.sixty)
        log(string.format("0-60 mph %.2f s (%s)", core.sixty, note))
        say(string.format("0-60 mph in %.2f s. %s.", core.sixty, note), 5)
    elseif event == "quarter" then
        local note = best("quarter_", core.quarter)
        log(string.format("quarter mile %.2f s at %.0f mph (%s)", core.quarter, core.trap * 2.23694, note))
        say(string.format("Quarter mile in %.2f s at %.0f mph. %s.", core.quarter, core.trap * 2.23694, note), 6)
    end
end)

---------------------------------------------------------------- the rpm on screen, while the revs are held
if ui and ui.on_hud then
    ui.on_hud(function()
        local h = hud
        if not h then return end
        local vw, vh = ui.viewport_size()
        if not vw or vw == 0 then vw, vh = 1920, 1080 end
        local k = vh / 1080
        local w, high = 340 * k, 112 * k
        local x, y = (vw - w) / 2, vh * 0.74
        local there = math.abs(h.rpm - h.want) < 60
        local r, g, b = 1, 0.72, 0.25
        if there then r, g, b = 0.65, 0.85, 0.30 end
        ui.draw_rect(x, y, w, high, 0.07, 0.08, 0.10, 0.82, 12 * k)
        ui.draw_text_px(x + w / 2, y + 10 * k, "LAUNCH CONTROL", 12 * k, 1, 1, 1, 0.6, 1, 1)
        ui.draw_text_px(x + w / 2, y + 26 * k, comma(h.want) .. " rpm", 32 * k, r, g, b, 1, 2, 1)
        local bx, by, bw, bh = x + 20 * k, y + 72 * k, w - 40 * k, 8 * k
        local function at(rpm: number): number return math.clamp(rpm / h.red, 0, 1) * bw end
        ui.draw_rect(bx, by, bw, bh, 1, 1, 1, 0.15, 4 * k)
        ui.draw_rect(bx, by, math.max(at(h.rpm), bh), bh, r, g, b, 1, 4 * k)
        ui.draw_rect(bx + at(h.want) - 1.5 * k, by - 4 * k, 3 * k, bh + 8 * k, 1, 1, 1, 1, 1)
        ui.draw_text_px(x + w / 2, y + 88 * k, "D-pad or arrows left / right", 12 * k, 1, 1, 1, 0.5, 0, 1)
    end)
end

vise.on_unload(function()
    hold(false)
    engine("free")
    save()
end)
log("2.0 loaded: stopped, hold handbrake + brake + gas. D-pad or arrows left / right set the rpm. Let go of the handbrake to launch")
