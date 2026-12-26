"""Runs the add-on's Lua with a stand-in for the game and for the module.

  uv run --no-project --with lupa recamcorder/gmod/check-lua.py

Finds typos, names that do not exist, and values that do not reach the module.
How it looks can only be seen in the game.
"""
import json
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
function V:Forward() return Of(1, 0, 0) end
function V:Right() return Of(0, -1, 0) end
function V:Up() return Of(0, 0, 1) end

function math.Clamp(v, a, b) return math.min(math.max(v, a), b) end
function math.Round(v) return math.floor(v + 0.5) end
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
for _, name in ipairs({ "MASK_SHOT", "MASK_SOLID_BRUSHONLY", "RT_SIZE_LITERAL", "MATERIAL_RT_DEPTH_NONE", "IMAGE_FORMAT_BGRA8888", "RENDERGROUP_OPAQUE" }) do _G[name] = 0 end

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
timer = { Create = function(name, delay, times, f) timers[name] = { at = now + delay, delay = delay, times = times, f = f } end }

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
util = { IsBinaryModuleInstalled = function(n) return n == "recamcorder" end,
    TraceLine = function(t) return { Hit = true, HitSky = t.mask == MASK_SOLID_BRUSHONLY and t.endpos.z > 9999, Fraction = 0.05, HitPos = t.endpos, HitNormal = Vector(0, 0, 1) } end }
render = setmetatable({
    GetLightColor = function() return Vector(0.5, 0.5, 0.5) end,
}, { __index = Stub("render") })
surface, cam, gui = Stub("surface"), Stub("cam"), Stub("gui")
vgui = { CursorVisible = function() return false end, Register = function() end }
materials = {}
function Material(name)
    local m = { set = {}, name = name }
    function m:IsError() return false end
    function m:SetTexture(k, v) assert(v ~= nil) end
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
    recamcorder = { GetSize = function() return 754, 480, 758, 484 end, GetStats = function() return { running = true } end }
    for _, f in ipairs(flat) do
        recamcorder[f] = function(...) calls[f] = (calls[f] or 0) + 1 sets[f] = { ... } return true end
    end
    recamcorder.Step = function(...)
        calls.Step = (calls.Step or 0) + 1
        sets.Step = { ... }
        assert(select("#", ...) == 15)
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
    for _, e in ipairs({ "RenderScreenspaceEffects", "PostDrawHUD" }) do for _, f in pairs(hooks[e]) do f() end end
end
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
    (here / f"addon/lua/autorun/client/recam_{n}.lua").read_text("utf8") for n in ("focus", "night"))))
assert read <= fields, read - fields

lua.execute("""
weapon = SWEP
function weapon:GetClass() return "weapon_recamcorder" end
function weapon:GetRecording() return true end
function weapon:GetTapeBefore() return 5 end
function weapon:GetRecordStart() return 0 end
state = { pitch = 1, yaw = 2, roll = 3, down = 0.01905, fov = 50, digital = 1, magnification = 1, focus = 0.4, blur = 0.02,
    gain = 1.5, noise = 0.002, distortion = 0.07, vignette = 0.3, smear = 1, infrared = 0, light = 0, searching = false, night = false }
hooks.PopulateToolMenu.Recam()
for _ = 1, 60 do Frame(Angle(10, 20, 0)) end
assert(calls.Step == 59 or calls.Step == 60, calls.Step)
-- Source: down and to the left are positive.
assert(view[1].z == 63 and view[2].x == 9 and view[2].y == 18 and view[2].z == 3 and view[3] == 50)
assert(sets.Step[2] == -10 and sets.Step[3] == -20 and math.abs(sets.Step[4] - 3.81) < 1e-6 and sets.Step[10] == 1)
assert(#sets.SetProbes == 18 and calls.SetProbes > 10 and calls.SetProbes < 25)
assert(materials["recamcorder/lens"].set["$c0_z"] == 1.5 and math.abs(materials["recamcorder/lens"].set["$c2_x"] - 0.75) < 1e-6)
assert(materials["recamcorder/noise"].set["$c0_z"] == 0.002 and materials["recamcorder/noise"].set["$c0_w"] == 0)
assert(materials["recamcorder/noise"].set["$c1_x"] == 754)
assert(files["recamcorder/mine.json"] == "{}")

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

-- Put away: the lamps go out and the tape stops.
holding = false
for _ = 1, 30 do Frame(Angle()) end
assert(lamps == 0 and calls.Stop == 1 and not RECAM.State())
RunConsoleCommand("recam_tape_enable", "1")
for _ = 1, 30 do Frame(Angle()) end
assert(calls.Start == 2 and not RECAM.ShowsDisplay())
""")

# Every setting of the core can be set, and nothing else is sent.
core = (here.parent / "core/src/camera/mod.rs").read_text("utf8")
block = core[core.index("pub struct Settings {"):core.index("impl Default for Settings")]
known, sent = set(re.findall(r"pub (\w+):", block)), json.loads(g.settings)
assert known == set(sent), known ^ set(sent)
assert sent["steady"] is False and sent["light"] is True and sent["year"] == 1998

# Variables that the menu, the README and the code name.
names = set(g.cvarlist) | set(g.commands)
print(f"{len(names)} variables and commands, {g.calls.Step} frames: fine")
