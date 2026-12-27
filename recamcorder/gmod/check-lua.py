"""Runs the add-on's Lua with a stand-in for the game and for the module.

  uv run --no-project --with lupa recamcorder/gmod/check-lua.py

Finds typos, names that do not exist, and values that do not reach the module.
How it looks can only be seen in the game.
"""
import json
import math
import re
from pathlib import Path

import lupa.luajit21 as lupa

here = Path(__file__).parent
lua = lupa.LuaRuntime()
lua.execute(r"""
now, frame, keys, calls, sets = 0, 0, {}, {}, {}
health, speed = 100, 200
cvarlist, callbacks, hooks, commands, timers = {}, {}, {}, {}, {}
-- Anything may be called on a stub, and gives another one.
local function Stub(name)
    return setmetatable({}, { __index = function(t, k)
        if k == "IsValid" then return function() return true end end
        return function(...) calls[name .. "." .. k] = (calls[name .. "." .. k] or 0) + 1 return Stub(name .. "." .. k) end
    end })
end
local V = {}
V.__index = V
local function Of(x, y, z) return setmetatable({ x = x, y = y, z = z, p = x, r = z }, V) end
function Vector(x, y, z) if type(x) == "table" then return Of(x.x, x.y, x.z) end return Of(x or 0, y or 0, z or 0) end
Angle, Color, angle_zero, color_white = Vector, function(...) return { ... } end, Of(0, 0, 0), {}
V.__add = function(a, b) return Of(a.x + b.x, a.y + b.y, a.z + b.z) end
V.__sub = function(a, b) return Of(a.x - b.x, a.y - b.y, a.z - b.z) end
V.__mul = function(a, k) if type(a) == "number" then a, k = k, a end return Of(a.x * k, a.y * k, a.z * k) end
function V:Length() return math.sqrt(self:Dot(self)) end
function V:Length2D() return math.sqrt(self.x ^ 2 + self.y ^ 2) end
function V:Dot(b) return self.x * b.x + self.y * b.y + self.z * b.z end
function V:GetNormalized() return self * (1 / math.max(self:Length(), 1e-9)) end
-- Pitch down, yaw to the left, roll to the right, in degrees.
local function Turned(a)
    local p, y, r = math.rad(a.x), math.rad(a.y), math.rad(a.z)
    return math.sin(p), math.cos(p), math.sin(y), math.cos(y), math.sin(r), math.cos(r)
end
function V:Forward() local sp, cp, sy, cy = Turned(self) return Of(cp * cy, cp * sy, -sp) end
function V:Right()
    local sp, cp, sy, cy, sr, cr = Turned(self)
    return Of(-sr * sp * cy + cr * sy, -sr * sp * sy - cr * cy, -sr * cp)
end
function V:Up()
    local sp, cp, sy, cy, sr, cr = Turned(self)
    return Of(cr * sp * cy + sr * sy, cr * sp * sy - sr * cy, cr * cp)
end

function math.Clamp(v, a, b) return math.min(math.max(v, a), b) end
function math.Round(v) return math.floor(v + 0.5) end
function table.Empty(t) for k in pairs(t) do t[k] = nil end end
unpack = unpack or table.unpack
CLIENT, SERVER = true, false
IN_ATTACK, IN_ATTACK2, IN_RELOAD, IN_USE = 1, 2048, 8192, 32
SWEP = { Primary = {}, Secondary = {} }
function AddCSLuaFile() end
function Model(m) return m end
function CurTime() return now end
RealTime = CurTime
function FrameTime() return 1 / 60 end
function FrameNumber() return frame end
function ScrW() return 1920 end
function ScrH() return 1080 end
function IsValid(v) return v ~= nil and v ~= NULL and v ~= false end
function isnumber(v) return type(v) == "number" end
function isstring(v) return type(v) == "string" end
for _, name in ipairs({ "MATERIAL_FOG_NONE", "MASK_SHOT", "MASK_SOLID_BRUSHONLY", "RT_SIZE_LITERAL", "MATERIAL_RT_DEPTH_NONE", "IMAGE_FORMAT_BGRA8888", "IMAGE_FORMAT_RGBA16161616F", "RENDERGROUP_OPAQUE" }) do _G[name] = 0 end

local C = {}
C.__index = C
function C:GetString() return self.v end
function C:GetFloat() return tonumber(self.v) or 0 end
function C:GetInt() return math.floor(self:GetFloat()) end
function C:GetBool() return self:GetInt() ~= 0 end
function CreateClientConVar(name, default, save, info, help, min, max)
    assert(not cvarlist[name], "twice: " .. name)
    assert(help, "no help: " .. name)
    cvarlist[name] = setmetatable({ v = default }, C)
    return cvarlist[name]
end
function GetConVar(name) return cvarlist[name] end
CreateClientConVar("volume", "1", 0, 0, "") CreateClientConVar("gmod_language", "ja", 0, 0, "")
cvars = { AddChangeCallback = function(name, f)
    assert(cvarlist[name], "no such variable: " .. name)
    callbacks[name] = callbacks[name] or {}
    table.insert(callbacks[name], f)
end }
concommand = { Add = function(name, f) commands[name] = f end }
function RunConsoleCommand(name, value)
    if commands[name] then return commands[name]() end
    local cv = assert(cvarlist[name], "no such command: " .. name)
    if cv.v == value then return end
    cv.v = value
    for _, f in ipairs(callbacks[name] or {}) do f() end
end
hook = { Add = function(event, name, f) hooks[event] = hooks[event] or {} hooks[event][name] = f end }
timer = { Create = function(name, delay, times, f) timers[name] = { at = now + delay, delay = delay, times = times, f = f } end,
    Exists = function(name) return timers[name] ~= nil end, Remove = function(name) timers[name] = nil end }

files = { ["rarvs/mine.json"] = "{}" }
file = {
    IsDir = function(d) for f in pairs(files) do if f:sub(1, #d + 1) == d .. "/" then return true end end return false end,
    CreateDir = function() end, Exists = function(f) return files[f] ~= nil end,
    Find = function() return { "mine.json" } end,
    Read = function(f) return files[f] end, Write = function(f, t) files[f] = t end,
}
system = { IsWindows = function() return true end, HasFocus = function() return true end }
bit = require("bit")
jit.arch = "x64"
chat = { AddText = function(...) error("message: " .. tostring(select(4, ...))) end }
sun = { direction = Vector(1, 0, 0), obstruction = 1 }
function EyeAngles() return Angle(0, 0, 0) end
util = { GetSunInfo = function() return sun end, IsBinaryModuleInstalled = function(n) return n == "recamcorder" end,
    TraceLine = function(t) return { Hit = true, HitSky = t.mask == MASK_SOLID_BRUSHONLY and t.endpos.z > 9999, Fraction = 0.05, HitPos = t.endpos, HitNormal = Vector(0, 0, 1) } end }
tone, hdr = Vector(1, 16, 16), false
render = setmetatable({
    GetHDREnabled = function() return hdr end,
    GetRenderTarget = function() return mirror end,
    GetViewSetup = function() return { fov = 90 } end,
    GetFogMode = function() return fogged and 1 or 0 end,
    GetFogDistances = function() return 400, 2000, 0 end,
    GetToneMappingScaleLinear = function() return tone end,
    SetToneMappingScaleLinear = function(v) tone = v end,
    SetGoalToneMappingScale = function() end,
    ResetToneMappingScale = function(v) assert(hdr) tone = Vector(v, 16, 16) end,
    GetLightColor = function() return Vector(0.5, 0.5, 0.5) end,
}, { __index = Stub("render") })
-- A box of 80 x 40 x 60 that moves by itself.
block = { pos = Vector(300, 60, 40), angles = Vector(0, 30, 0) }
for name, value in pairs({ IsWorld = false, IsWeapon = false, GetNoDraw = false, IsDormant = false, GetParent = false, GetModelRadius = 50,
    IsPlayer = false, IsNPC = false, IsNextBot = false, IsRagdoll = false, OBBMins = Vector(-40, -20, 0), OBBMaxs = Vector(40, 20, 60) }) do
    block[name] = function() return value end
end
function block:GetPos() return self.pos end
function block:GetAngles() return self.angles end
ents = { FindInSphere = function() return { LocalPlayer(), block } end }
render.SetMaterial = function(m) if m.set then local copy = {} for k, v in pairs(m.set) do copy[k] = v end table.insert(m.drawn, copy) end end
surface, cam, gui = Stub("surface"), Stub("cam"), Stub("gui")
vgui = { CursorVisible = function() return false end, Register = function() end }
-- Panels that keep their text, in the order they were made.
panels = {}
function vgui.Create(class)
    local p = { class = class, Add = function(_, c) return vgui.Create(c) end, SetText = function(self, v) assert(type(v) == "string") self.text = v end }
    panels[#panels + 1] = p
    return setmetatable(p, { __index = function() return function() return Stub("panel") end end })
end
TOP, FILL = 1, 2
materials = {}
function Material(name)
    local m = { set = {}, name = name, drawn = {} }
    function m:IsError() return false end
    function m:SetTexture(k, v) assert(v ~= nil) m.set[k] = v end
    function m:SetFloat(k, v) assert(type(v) == "number" and v == v, name .. " " .. k) self.set[k] = v end
    materials[name] = m
    return m
end
CreateMaterial = Material
function GetRenderTargetEx(name) return name end
lamps = 0
function ProjectedTexture() lamps = lamps + 1 local l = Stub("lamp") return setmetatable({ Remove = function() lamps = lamps - 1 end }, getmetatable(l)) end
spawnmenu = { AddToolMenuOption = function(tab, category, name, text, _, _, f)
    local panel = {}
    local function Row(_, label, cv) assert(cvarlist[cv] or commands[cv], "no such setting: " .. tostring(cv)) return Stub("panel") end
    panel.CheckBox, panel.NumSlider, panel.ComboBox, panel.Button, panel.TextEntry = Row, Row, Row, Row, Row
    function panel:Help() end
    function panel:ControlHelp() end
    f(panel)
end }

local player = { Alive = function() return true end, ShouldDrawLocalPlayer = function() return false end,
    KeyDown = function(_, k) return keys[k] == true end, GetVelocity = function() return Vector(speed, 0, 0) end,
    GetVehicle = function() return NULL end, GetAimVector = function() return Vector(1, 0, 0) end,
    OnGround = function() return true end, Health = function() return health end, WaterLevel = function() return 0 end, EyePos = function() return Vector(0, 0, 64) end }
function LocalPlayer() return player end
function GetViewEntity() return player end
holding = true
function player:GetActiveWeapon() return holding and weapon or NULL end

function require(name)
    assert(name == "recamcorder")
    local flat = { "SetKnobs", "SetCamera", "Step", "SetProbes", "Refocus", "Rest", "SetSound", "Start", "Stop", "StartSound" }
    osdText = { "<pos=1,2>{counter}", "{stamp}" }
    recamcorder = { GetOsdText = function() return unpack(osdText) end, GetSize = function() return 754, 480, 758, 484 end, GetStats = function() return { running = true } end }
    for _, f in ipairs(flat) do
        recamcorder[f] = function(...) calls[f] = (calls[f] or 0) + 1 sets[f] = { ... } return true end
    end
    recamcorder.Step = function(...)
        calls.Step = (calls.Step or 0) + 1
        sets.Step = { ... }
        assert(select("#", ...) == 17)
        for i, v in ipairs(sets.Step) do assert(type(v) == "number", "Step " .. i) end
        return state
    end
end

function Frame(eye)
    now, frame = now + 1 / 60, frame + 1
    for name, t in pairs(timers) do
        if now >= t.at then
            if t.times == 1 then timers[name] = nil else t.at = now + t.delay end
            t.f()
        end
    end
    for _, f in pairs(hooks.Think) do f() end
    if holding then view = { weapon:CalcView(player, Vector(0, 0, 64), eye, 75) } weapon:CalcView(player, Vector(0, 0, 64), eye, 75) end
    for _, f in pairs(hooks.RenderScene) do f() end
    scene = tone.x
    -- The sky, a mirror, the depth, then the scene itself.
    local Opaque = hooks.PostDrawOpaqueRenderables.Recam_SSAO
    Opaque(false, true, true)
    mirror = {}
    Opaque(false, false, false)
    mirror = nil
    Opaque(true, false, false)
    early = nil
    local mix = materials["recam_ssao/mix"]
    local before = mix and #mix.drawn or 0
    Opaque(false, false, false)
    mix = materials["recam_ssao/mix"]
    early = (mix and #mix.drawn or 0) - before
    hooks.PostDrawTranslucentRenderables.Recam_Room(false, false)
    for _, e in ipairs({ "RenderScreenspaceEffects", "PostDrawHUD" }) do for _, f in pairs(hooks[e]) do f() end end
    mix = materials["recam_ssao/mix"]
    late = (mix and #mix.drawn or 0) - before - early
end
""")

# The shade works without the camcorder.
ssao = (here / "ssao/lua/autorun/client/recam_ssao.lua").read_text("utf8")
lua.execute(ssao)
lua.execute("""
holding = false
hooks.Think = {}
hooks.PostDrawTranslucentRenderables = { Recam_Room = function() end }
hooks.PostDrawHUD = {}
Frame()
assert(early == 1 and late == 0 and hooks.NeedsDepthPass.Recam_SSAO())
local M = function(name) return materials["recam_ssao/" .. name].set end
assert(math.abs(M("seen")["$c0_z"] - 1) < 1e-9 and math.abs(M("seen")["$c0_w"] - 9 / 16) < 1e-9)
assert(M("seen")["$c1_z"] == 0) -- nothing in the hands
assert(M("seen_blur")["$basetexture"] == "recam_ssao_found_960x540" and M("mix")["$texture1"] == "recam_ssao_seen_1920x1080")
assert(#materials["recam_ssao/light"].drawn == 0 and M("mix")["$c1_y"] == 0)
RunConsoleCommand("recam_ssgi", "50") RunConsoleCommand("recam_ssao_full", "1")
fogged = true
Frame()
assert(M("mix")["$c0_y"] == 0.5 and M("mix")["$c1_x"] == 0.1 and M("mix")["$c1_y"] == 0.5 and M("mix")["$texture2"] == "recam_ssao_smooth_1920x1080")
assert(M("seen_blur")["$c1_x"] == 1 / 1920 and M("light_blur")["$c1_x"] == 1 / 960 and M("light_smooth")["$c1_z"] == 4)
-- Late: once all the same, and the fog is still known.
RunConsoleCommand("recam_ssao_late", "1")
Frame()
assert(early == 0 and late == 1 and M("mix")["$c1_y"] == 0.5)
RunConsoleCommand("recam_ssao", "0")
Frame()
assert(early == 0 and late == 0 and not hooks.NeedsDepthPass.Recam_SSAO())
for name, value in pairs({ ssao = "1", ssao_late = "0", ssgi = "0", ssao_full = "0" }) do RunConsoleCommand("recam_" .. name, value) end
hooks.PostDrawTranslucentRenderables, fogged, holding = nil, false, true
""")

for f in sorted((here / "addon/lua/autorun/client").glob("*.lua")):
    lua.execute(f.read_text("utf8"))
source = (here / "addon/lua/weapons/weapon_recamcorder.lua").read_text("utf8")
lua.execute(source)
g = lua.globals()

# The fields that lua.rs sends are the ones the add-on reads.
module = (here / "src/lua.rs").read_text("utf8")
block = module[module.index("let numbers = ["):module.index("/// `recamcorder.SetProbes")]
fields = set(re.findall(r'\(c"(\w+)", o\.', block))
read = set(re.findall(r"\bstate\.(\w+)", source + "".join(
    (here / f"addon/lua/autorun/client/recam_{n}.lua").read_text("utf8") for n in ("focus", "night", "motion"))))
assert read <= fields, read - fields

lua.execute("""
weapon = SWEP
function Moved() -- the block and the camera, and what the shaders are told of it
    local last = {}
    for _, name in ipairs({ "motion_data", "motion", "motion_blur" }) do last[name] = materials["recamcorder/" .. name].drawn end
    return last
end
function weapon:GetClass() return "weapon_recamcorder" end
function weapon:GetRecording() return true end
function weapon:GetTapeBefore() return 5 end
function weapon:GetRecordStart() return 0 end
state = { pitch = 1, yaw = 2, roll = 3, down = 0.01905, fov = 50, digital = 1, magnification = 1, focus = 0.4, blur = 0.02,
    gain = 1.5, noise = 0.002, shutter = 1 / 60, distortion = 0.07, vignette = 0.3, iris = 1, iris_blades = 2, af_reach = 0.12, glare = 1, glare_knee = 0.7, flare = 1, dirt = 1, lens_x = 0.05, lens_y = -0.02, smear = 1, smear_threshold = 0.9, smear_length = 0.2, infrared = 0, light = 0, searching = false, night = false }
hooks.PopulateToolMenu.Recam()
hooks.PopulateToolMenu.Recam_SSAO()
for _ = 1, 60 do Frame(Angle(10, 20, 0)) end
assert(calls.Step == 59 or calls.Step == 60, calls.Step)
-- Source: down and to the left are positive.
assert(view[1].z == 63 and view[2].x == 9 and view[2].y == 18 and view[2].z == 3 and view[3] == 50)
assert(sets.Step[2] == -10 and sets.Step[3] == -20 and math.abs(sets.Step[4] - 3.81) < 1e-6 and sets.Step[10] == 1)
assert(#sets.SetProbes == 18 and calls.SetProbes > 10 and calls.SetProbes < 25)
assert(materials["recamcorder/lens"].set["$c0_z"] == 1.5 and math.abs(materials["recamcorder/lens"].set["$c2_x"] - 0.75) < 1e-6)
assert(materials["recamcorder/noise"].set["$c0_z"] == 0.002 and materials["recamcorder/noise"].set["$c0_w"] == 0)
assert(materials["recamcorder/noise"].set["$c1_x"] == 754)
local focus = materials["recamcorder/focus"].set
assert(math.abs(focus["$c1_w"] - 1.16) < 1e-9 and focus["$c2_x"] > 1 and focus["$c2_x"] < 1.3 and focus["$c2_y"] == 2)
-- A polygon: round when open, sharp when closed, and as large as a circle.
local glow = materials["recamcorder/glow_spread"].set
state.iris_blades = 6
Frame(Angle(10, 20, 0))
assert(focus["$c1_w"] == 1 and math.abs(focus["$c2_x"] - 1) < 1e-9 and focus["$c2_y"] == 6)
assert(glow["$c1_x"] == 6 and glow["$c1_y"] == 0 and math.abs(glow["$c1_z"] - 8.6) < 1e-9)
state.iris = 0.5
Frame(Angle(10, 20, 0))
assert(math.abs(focus["$c1_w"] - 2 / math.sqrt(3)) < 1e-9)
assert(math.abs(focus["$c2_x"] - math.sqrt(math.pi / (2 * math.sqrt(3)))) < 1e-3)
assert(glow["$c1_y"] == 0.56 and glow["$c1_z"] > 8.6 and glow["$c1_z"] < 11)
state.iris, state.iris_blades = 1, 2
Frame(Angle(10, 20, 0))
assert(materials["recamcorder/glow"].set["$c2_x"] == 0.7 and materials["recamcorder/flare_spots"].set["$c3_w"] == 0.7)
-- Glare and flare take their light before the blur, and it is spread like the picture.
for name, target in pairs({ glow = "glow_spread", flare = "flare_spread" }) do
    local light = materials["recamcorder/motion_" .. name].set
    assert(light["$c0_x"] == 1 / 160, name)
    assert(light["$basetexture"] == (name == "glow" and "recam_glow_spots_v1" or "recam_flare_spots_v1"), light["$basetexture"])
    assert(materials["recamcorder/" .. target].set["$basetexture"] == "recam_motion_" .. name .. "_v1", name)
end
assert(materials["recamcorder/lens"].set["$c1_x"] == 1 and materials["recamcorder/glow"].set["$c0_z"] == 0
    and materials["recamcorder/glow_spread"].set["$c0_z"] == 1)
local lens = materials["recamcorder/lens"].set
assert(lens["$c1_y"] == 0.2 and lens["$c1_z"] == 1 and lens["$c2_z"] == 0.9)
assert(files["recamcorder/mine.json"] == "{}")
-- Flare and dirt: both are where the stabiliser puts the lens.
local dirt, flare = materials["recamcorder/dirt"].set, materials["recamcorder/flare"].set
assert(lens["$c3_x"] == 1 and lens["$c3_y"] == 1 and dirt["$c0_z"] == 1 and math.abs(dirt["$c0_w"] - 0.1) < 1e-9)
assert(dirt["$c1_x"] == 0.05 and dirt["$c1_y"] == -0.02 and flare["$c2_x"] == 0.05 and flare["$c2_y"] == -0.02 and flare["$c2_w"] == 1)
assert(flare["$c0_z"] == 2 and flare["$c1_w"] == 1 and flare["$c3_x"] == 0 and flare["$c3_z"] == 1)
-- The sun at the upper right edge of the 4:3 picture, then behind something, then none.
sun.direction = Vector(1, -math.tan(math.rad(25)), 0.75 * math.tan(math.rad(25)))
Frame(Angle(10, 20, 0))
assert(math.abs(flare["$c3_x"] - 4 / 3) < 1e-9 and math.abs(flare["$c3_y"] + 1) < 1e-9 and flare["$c3_z"] == 1)
sun.obstruction = 0
Frame(Angle(10, 20, 0))
assert(flare["$c3_z"] == 0)
sun, state.flare, state.dirt = nil, 0, 0
Frame(Angle(10, 20, 0))
assert(lens["$c3_x"] == 0 and lens["$c3_y"] == 0)
state.flare, state.dirt = 1, 1
assert(select("#", hooks.GetMotionBlurValues.Recam_Motion()) == 4 and hooks.NeedsDepthPass.Recam_Motion())

assert(materials["recam_ssao/seen"].set["$c1_z"] == 0)
-- The shade: only through the camcorder, unless it is set to always.
assert(early == 1 and late == 0)
holding = false
Frame(Angle(10, 20, 0))
assert(early == 0 and late == 0)
RunConsoleCommand("recam_ssao", "2")
Frame(Angle(10, 20, 0))
assert(early == 1 and late == 0)
RunConsoleCommand("recam_ssao_show", "1")
Frame(Angle(10, 20, 0))
assert(early == 0 and late == 1)
RunConsoleCommand("recam_ssao_show", "0")
RunConsoleCommand("recam_ssao", "1")
holding = true
for _ = 1, 3 do Frame(Angle(10, 20, 0)) end

-- Light above white: the scene is drawn darker, and the lens turns it up again.
assert(sets.Step[16] == 0 and lens["$c2_w"] == 0 and lens["$c0_w"] == 1 and focus["$c2_z"] == 0 and glow["$c1_w"] == 0)
hdr = true
Frame(Angle(10, 20, 0))
assert(sets.Step[16] == 1 and math.abs(scene - 1.5 / 8) < 1e-9 and math.abs(lens["$c2_w"] - 8) < 1e-9 and lens["$c0_z"] == 1)
assert(focus["$c2_z"] == 8 and glow["$c1_w"] == 8 and lens["$c1_x"] == 1 and lens["$c0_w"] == 1 and tone.x == 1.5)
-- A lamp as bright as the white of the game stays strong light when the exposure goes down, but not all the way.
for gain, white in pairs({ [0.75] = 0.75, [0.25] = 0.6 }) do
    state.gain = gain
    Frame(Angle(10, 20, 0))
    assert(math.abs(lens["$c0_w"] - white) < 1e-9 and math.abs(glow["$c1_w"] - 8 / white) < 1e-9)
end
state.gain = 1.5
Frame(Angle(10, 20, 0))
assert(RECAM.Focus.RoomText():find("8.0 x white", 1, true))
RunConsoleCommand("recam_hdr", "0")
Frame(Angle(10, 20, 0))
assert(sets.Step[16] == 0 and scene == 1 and lens["$c2_w"] == 0 and lens["$c0_z"] == 1.5)
RunConsoleCommand("recam_hdr", "3")
-- Night vision goes without, and so does the game once the camcorder is put away.
RunConsoleCommand("recam_night", "1")
Frame(Angle(10, 20, 0))
assert(sets.Step[16] == 0 and scene == 1)
RunConsoleCommand("recam_night", "0")
Frame(Angle(10, 20, 0))
assert(scene < 1)
holding = false
Frame(Angle(10, 20, 0))
assert(scene == 1)
holding, hdr = true, false
for _ = 1, 30 do Frame(Angle(10, 20, 0)) end
assert(RECAM.Focus.RoomText():find("cut off", 1, true))

-- A hit counts once; healing and running do not count.
assert(sets.Step[15] == 0)
health = 70
Frame(Angle(10, 20, 0))
assert(sets.Step[15] == 0.5)
health = 100
Frame(Angle(10, 20, 0))
assert(sets.Step[15] == 0)
speed = 1000
Frame(Angle(10, 20, 0))
assert(sets.Step[15] > 0.7 and sets.Step[15] < 1)
speed = 200
Frame(Angle(10, 20, 0))
assert(sets.Step[15] == 0)
assert(sets.SetSound[1] == 1 and RECAM.ShowsDisplay())

-- Switches: once per press, and the zoom stays where it is.
keys[IN_USE], keys[IN_ATTACK2] = true, true
for _ = 1, 20 do Frame(Angle()) end
assert(cvarlist.recam_steady.v == "0" and sets.Step[11] == 0)
keys[IN_USE], keys[IN_ATTACK2] = false, false
Frame(Angle())
keys[IN_ATTACK2] = true
Frame(Angle())
assert(sets.Step[11] == 1 and cvarlist.recam_steady.v == "0")
keys[IN_ATTACK2], keys[IN_USE], keys[IN_ATTACK] = false, true, true
for _ = 1, 20 do Frame(Angle()) end
keys[IN_ATTACK] = false
keys[IN_RELOAD] = true
for _ = 1, 20 do Frame(Angle()) end
keys = {}
assert(cvarlist.recam_light.v == "1" and cvarlist.recam_night.v == "1")
state.night, state.infrared, state.light = true, 1, 1
for _ = 1, 10 do Frame(Angle()) end
assert(lamps == 2 and materials["recamcorder/night"].set["$c0_y"] == 60)
assert(materials["recamcorder/noise"].set["$c0_w"] == 1)
settings = sets.SetCamera[1]
for _, step in ipairs({ { "close", "1.6" }, { "close", "2" }, { "open", "1.6" }, { "open", "0" }, { "open", "0" } }) do
    commands["recam_iris_" .. step[1]]()
    assert(cvarlist.recam_iris.v == step[2])
end
-- The wheel turns the focus ring only with USE, and nothing of it is lost while the setting is sent.
local wheel = hooks.PlayerBindPress.Recam_Focus
assert(not wheel(LocalPlayer(), "invprev", true) and cvarlist.recam_mf.v == "0")
keys[IN_USE] = true
assert(wheel(LocalPlayer(), "invprev", true) and wheel(LocalPlayer(), "invprev", true) and cvarlist.recam_mf.v == "1")
assert(not wheel(LocalPlayer(), "+attack", true))
keys[IN_USE] = nil
local turned = 0
for _ = 1, 10 do Frame(Angle()) turned = turned + sets.Step[17] end
assert(turned == 2 and sets.SetCamera[1]:find('"manual_focus":true', 1, true) and sets.SetCamera[1]:find('"focus_speed":100', 1, true))
commands["+recam_focus_near"]()
for _ = 1, 60 do Frame(Angle()) turned = turned + sets.Step[17] end
commands["-recam_focus_near"]()
Frame(Angle())
assert(math.abs(turned - 2 + 25) < 0.01 and sets.Step[17] == 0, turned)
commands.recam_mf_toggle()
assert(cvarlist.recam_mf.v == "0")
RunConsoleCommand("recam_iris", "2.8")
RunConsoleCommand("recam_iris_blades", "7")
for _ = 1, 10 do Frame(Angle()) end
assert(sets.SetCamera[1]:find('"iris":2.800', 1, true) and sets.SetCamera[1]:find('"iris_blades":7,', 1, true))
RunConsoleCommand("recam_iris", "0")
RunConsoleCommand("recam_iris_blades", "2")

-- The user's own display: seen while it is written, kept when the window closes.
assert(sets.SetCamera[1]:find('"osd_battery":true', 1, true) and not sets.SetCamera[1]:find("osd_text", 1, true))
commands.recam_osd_edit()
local fields = {}
for _, p in ipairs(panels) do if p.class == "DTextEntry" then fields[#fields + 1] = p end end
assert(#fields == 2 and fields[1].text == osdText[1] and fields[2].text == osdText[2] and cvarlist.recam_osd.v == "3")
fields[1]:OnValueChange('a "b" \\\\{\\nあ')
for _ = 1, 30 do Frame(Angle()) end
assert(files["recamcorder/osd.txt"] == 'a "b" \\\\{\\nあ' and files["recamcorder/osd_tape.txt"] == "{stamp}")
osdSent = sets.SetCamera[1]
fields[2]:OnValueChange("CAM 2")
panels[1]:OnRemove()
assert(files["recamcorder/osd_tape.txt"] == "CAM 2" and sets.SetCamera[1]:find('"osd_tape_text":"CAM 2"', 1, true))
RunConsoleCommand("recam_osd", "1")

-- The display speaks the language of the menu, or the one that is chosen.
for _, case in ipairs({ { "ja", "0", true }, { "en", "0", false }, { "ja", "1", false }, { "en", "2", true }, { "ja", "0", true } }) do
    cvarlist.gmod_language.v = case[1]
    RunConsoleCommand("recam_osd_language", case[2])
    RECAM.ApplyCamera()
    assert(sets.SetCamera[1]:find('"osd_japanese":' .. tostring(case[3]), 1, true), table.concat({ case[1], case[2] }, " "))
end

-- Night vision measures the middle fifth of the filmed 3/4 of the screen, then all of that.
local parts = {}
surface.DrawTexturedRectUV = function(x, y, w, h, u0, v0, u1, v1) if w == h then parts[w] = { u0, v0, u1, v1 } end end
local function Near(a, b) for i = 1, 4 do assert(math.abs(a[i] - b[i]) < 1e-9, a[i]) end end
RunConsoleCommand("recam_ae_whole", "0")
for _ = 1, 10 do Frame(Angle()) end
Near(parts[256], { 0.425, 0.4, 0.575, 0.6 })
Near(parts[8], { 0, 0, 1, 1 })
assert(sets.SetCamera[1]:find('"ae_whole":false', 1, true) and sets.SetCamera[1]:find('"af_whole":false', 1, true))
RunConsoleCommand("recam_ae_whole", "1")
for _ = 1, 10 do Frame(Angle()) end
Near(parts[256], { 0, 0, 1, 1 })

-- Put away: the lamps go out and the tape stops.
holding = false
for _ = 1, 30 do Frame(Angle()) end
assert(lamps == 0 and calls.Stop == 3 and not RECAM.State())
RunConsoleCommand("recam_tape_enable", "1")
for _ = 1, 30 do Frame(Angle()) end
assert(calls.Start == 4 and not RECAM.ShowsDisplay())
""")

# The way of points by the numbers for the shader, and by where they really were.
g.holding = True
lua.execute("""
health, keys = 100, {}
state.night, state.infrared, state.light, state.pitch, state.yaw, state.roll, state.down = false, 0, 0, 0, 0, 0, 0
at = Vector(0, 0, 64)
function Shot(i) -- frame i of a pan with a step to the side, past a turning block
    block.pos, block.angles = Vector(300 + 5 * i, 60 - 8 * i, 40), Vector(0, 30 + 4 * i, 2 * i)
    state.fov = 60 - i
    now, frame = now + 1 / 60, frame + 1
    weapon:CalcView(LocalPlayer(), Vector(3 * i, -4 * i, 64 + i), Angle(2 * i, -3 * i, i), 75)
end
for i = -9, 0 do Shot(i) end
for _, m in pairs(Moved()) do for k in pairs(m) do m[k] = nil end end
RECAM.Motion.Draw()
""")
drawn = g.Moved()


def rows(set, count=3, flip=False):
    names = "xyzw"
    if flip:
        return [[set[f"$c{c}_{names[r]}"] for c in range(4)] for r in range(3)]
    return [[set[f"$c{r}_{c}"] for c in names] for r in range(count)]


def dot(a, b):
    return sum(p * q for p, q in zip(a, b))


def seen(i, point):
    """Where a point is in the picture of frame i, and how deep."""
    lua.execute(f"local a = Angle({2 * i}, {-3 * i}, {i}) f, r, u = a:Forward(), a:Right(), a:Up()")
    up = math.tan(math.radians(60 - i) / 2) * 3 / 4
    away = [p - q for p, q in zip(point, (3 * i, -4 * i, 64 + i))]
    f, r, u = (dot((v.x, v.y, v.z), away) for v in (g.f, g.r, g.u))
    return r / f / (up * 16 / 9), u / f / up, f


def block(i, local):
    lua.execute(f"local a = Vector(0, {30 + 4 * i}, {2 * i}) f, r, u = a:Forward(), a:Right(), a:Up()")
    return [p + v * local[0] - w * local[1] + z * local[2] for p, v, w, z in zip(
        (300 + 5 * i, 60 - 8 * i, 40), (g.f.x, g.f.y, g.f.z), (g.r.x, g.r.y, g.r.z), (g.u.x, g.u.y, g.u.z))]


assert len(drawn.motion) == 1 and drawn.motion[1]["$c3_x"] == 1 and len(drawn.motion_data) == 2
camera, thing, box = rows(drawn.motion[1]), rows(drawn.motion_data[1], flip=True), rows(drawn.motion_data[2], flip=True)
assert [drawn.motion_data[i]["$c0_w"] for i in (1, 2)] == [0, 1]
for table, was, now, inside in (
    (camera, (500, 100, 0), (500, 100, 0), False),
    (camera, (250, -80, 130), (250, -80, 130), False),
    (thing, block(-1, (39, 19, 59)), block(0, (39, 19, 59)), True),
    (thing, block(-1, (-39, -10, 1)), block(0, (-39, -10, 1)), True),
):
    x, y, depth = seen(0, now)
    place = (1, x, y, 4000 / depth)
    assert (max(abs(dot(row, place)) for row in box) <= place[3]) == inside
    before = [dot(row, place) + p for row, p in zip(table, place)]
    true = seen(-1, was)
    assert abs(before[1] / before[0] - true[0]) < 1e-6 and abs(before[2] / before[0] - true[1]) < 1e-6, (before, true)

# Every setting of the core can be set, and nothing else is sent.
core = (here.parent / "core/src/camera/mod.rs").read_text("utf8")
block = core[core.index("pub struct Settings {"):core.index("impl Default for Settings")]
known, sent = set(re.findall(r"pub (\w+):", block)), json.loads(g.settings)
own = json.loads(g.osdSent)
assert known == set(own), known ^ set(own)
assert own["osd"] == 3 and own["osd_text"] == 'a "b" \\{\nあ' and own["osd_tape_text"] == "{stamp}"
assert sent["steady"] is False and sent["light"] is True and sent["year"] == 1998

# Variables that the menu, the README and the code name.
names = set(g.cvarlist) | set(g.commands)
print(f"{len(names)} variables and commands, {g.calls.Step} frames: fine")
