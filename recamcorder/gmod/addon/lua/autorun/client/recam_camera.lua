-- The camcorder's settings, and what goes between the game and the simulation
-- of the camcorder in the module (recamcorder/core/src/camera).

RECAM = RECAM or {}

RECAM.METRES = 0.01905 -- per unit

-- Name of the variable without recam_, name in the module, default, lowest,
-- highest, help. A range of 0 to 1 is a switch.
local SETTINGS = {
    { "shake", "hand_shake", 100, 0, 200, "hand shake in percent" },
    { "shock", "shock", 100, 0, 200, "how much a hit disturbs the tape in percent (hard landings, crashes, damage, blasts)" },
    { "steady", "steady", 1, 0, 1, "image stabiliser" },
    { "zoom", "zoom_max", 12, 1, 40, "optical zoom at the long end" },
    { "digital_zoom", "digital_zoom", 1, 1, 20, "digital zoom after the optical one; 1 = none" },
    { "fov", "fov_wide", 60, 30, 100, "field of view at the wide end" },

    { "af", "autofocus", 1, 0, 1, "autofocus; 0 = everything is sharp" },
    { "af_whole", "af_whole", 0, 0, 1, "what the autofocus looks at: 0 = spot in the middle, 1 = whole picture" },
    { "af_blur", "blur", 100, 0, 200, "strength of the blur in percent" },
    { "af_hunt", "hunt", 100, 0, 300, "how easily the autofocus loses the subject in percent; 0 = only when it has to" },
    { "breathing", "breathing", 100, 0, 300, "how much the angle of view changes with the focus in percent" },
    { "distortion", "distortion", 100, 0, 300, "distortion of the lens in percent" },
    { "vignette", "vignette", 100, 0, 200, "dark corners in percent" },
    { "glare", "glare", 100, 0, 300, "glare around bright spots, in the shape of the iris, in percent" },
    { "ccd_smear", "smear", 100, 0, 300, "vertical streaks of the CCD at bright spots in percent" },
    { "ccd_smear_threshold", "smear_threshold", 90, 0, 95, "light from which the streaks start, in percent of white" },
    { "ccd_smear_length", "smear_length", 20, 1, 100, "how far the streaks reach up and down, in percent of the picture height" },
    { "motion_blur", "motion_blur", 100, 0, 400, "blur of what moves in percent; 100 = shutter open for 1/60 s" },
    { "exposure", "auto_exposure", 1, 0, 1, "automatic exposure" },
    { "ae_whole", "ae_whole", 1, 0, 1, "what the automatic exposure and night vision measure: 0 = spot in the middle, 1 = whole picture" },
    { "iris", "iris", 0, 0, 22, "iris as f-number, 1.6 (open) to 22; 0 = automatic" },
    { "iris_blades", "iris_blades", 2, 2, 12, "blades of the iris, which shape the blur and the glare: 2 = diamond of a camcorder, 3 to 12 = polygon" },

    { "light", "light", 0, 0, 1, "video light" },
    { "light_power", "light_power", 100, 0, 200, "video light in percent" },
    { "night", "night", 0, 0, 1, "night vision" },
    { "night_lamp", "night_lamp", 100, 0, 200, "infrared lamp in percent" },
    { "night_gain", "night_gain", 100, 10, 300, "most gain of the night vision in percent" },
    { "night_noise", "night_noise", 100, 0, 200, "noise of the night vision in percent" },

    { "picture", "picture", 0, 0, 2, "0 = played back from the tape, 1 = viewfinder, 2 = video output of the camera; 1 and 2 record nothing, REC and the counter only show" },
    { "osd", "osd", 1, 0, 2, "display: 0 = off, 1 = everything, 2 = only the date and time" },
    { "tape", "tape_minutes", 120, 5, 480, "length of the tape in minutes" },
    { "battery", "battery_minutes", 110, 5, 480, "life of the battery in minutes" },
    { "clock", "clock", 0, 0, 2, "0 = clock of the PC, 1 = runs from the set date, 2 = stands at the set date" },
    { "year", "year", 1998, 1980, 2099, "set date, year" },
    { "month", "month", 10, 1, 12, "set date, month" },
    { "day", "day", 31, 1, 31, "set date, day" },
    { "hour", "hour", 21, 0, 23, "set time, hour" },
    { "minute", "minute", 34, 0, 59, "set time, minute" },
    { "stamp", "stamp", 0, 0, 2, "0 = time and date, 1 = only the date, 2 = only the time" },
    { "date_format", "date_format", 0, 0, 2, "0 = OCT. 31 1998, 1 = 1998.10.31, 2 = 31.10.1998" },
    { "24h", "clock_24h", 0, 0, 1, "24-hour clock" },
    { "seconds", "seconds", 0, 0, 1, "show the seconds" },

    { "mic_wind", "mic_wind", 100, 0, 200, "wind noise in percent" },
    { "mic_clip", "mic_clip", 100, 0, 200, "clipping of loud sounds in percent" },
    { "mic_handling", "mic_handling", 100, 0, 200, "steps, knocks and zoom motor in percent" },
    { "mic_hiss", "mic_hiss", 100, 0, 200, "hiss of the microphone in percent" },
    { "mic_tape", "mic_tape", 1, 0, 1, "record the sound on the tape too" },
}
-- These are whole numbers in the module.
local WHOLE = { picture = true, osd = true, clock = true, year = true, month = true, day = true, hour = true, minute = true,
    stamp = true, date_format = true, iris_blades = true }

CreateClientConVar("recam_mic", "1", true, false, "Camcorder: hear the game through its microphone", 0, 1)

local CV = {}

-- Also called when the module starts.
function RECAM.ApplyCamera()
    if not RECAM.Running() then return end
    local out = {}
    for i, s in ipairs(SETTINGS) do
        local cv, text = CV[s[1]], nil
        if s[4] == 0 and s[5] == 1 then
            text = tostring(cv:GetBool())
        elseif WHOLE[s[1]] then
            text = string.format("%d", cv:GetInt())
        else
            text = string.format("%.3f", cv:GetFloat())
        end
        out[i] = string.format('"%s":%s', s[2], text)
    end
    local ok, err = recamcorder.SetCamera("{" .. table.concat(out, ",") .. "}")
    if not ok then RECAM.Say(err) end
end

for _, s in ipairs(SETTINGS) do
    local name = "recam_" .. s[1]
    CV[s[1]] = CreateClientConVar(name, tostring(s[3]), true, false, "Camcorder: " .. s[6], s[4], s[5])
    cvars.AddChangeCallback(name, function()
        -- A slider sends many values a second.
        timer.Create("Recam_ApplyCamera", 0.05, 1, RECAM.ApplyCamera)
    end, "Recam_Camera")
end

function RECAM.Setting(name) return CV[name] end

local out
local lastStep = -100

-- What the camcorder does now, or nil while it is not in use.
function RECAM.State()
    if RealTime() - lastStep < 0.25 then return out end
end

for _, name in ipairs({ "steady", "night", "light" }) do
    concommand.Add("recam_" .. name .. "_toggle", function()
        RunConsoleCommand("recam_" .. name, CV[name]:GetBool() and "0" or "1")
    end, nil, "Camcorder: switch it on or off")
end
for _, name in ipairs({ "night", "light" }) do
    cvars.AddChangeCallback("recam_" .. name, function()
        if RECAM.State() then surface.PlaySound("buttons/lightswitch2.wav") end
    end, "Recam_Click")
end

-- The settings of the iris: automatic, then from open to closed.
RECAM.STOPS = { "0", "1.6", "2", "2.8", "4", "5.6", "8", "11", "16", "22" }

local function TurnIris(way)
    local now, at = CV.iris:GetFloat(), 1
    for i, stop in ipairs(RECAM.STOPS) do
        if now >= tonumber(stop) - 0.01 then at = i end
    end
    RunConsoleCommand("recam_iris", RECAM.STOPS[math.Clamp(at + way, 1, #RECAM.STOPS)])
end
concommand.Add("recam_iris_close", function() TurnIris(1) end, nil, "Camcorder: close the iris by one stop; from automatic it starts open")
concommand.Add("recam_iris_open", function() TurnIris(-1) end, nil, "Camcorder: open the iris by one stop; after F1.6 it is automatic")

concommand.Add("recam_focus", function()
    if RECAM.State() then recamcorder.Refocus() end
end, nil, "Camcorder: focus again")

concommand.Add("recam_now", function()
    local now = os.date("*t")
    for name, value in pairs({ year = now.year, month = now.month, day = now.day, hour = now.hour, minute = now.min }) do
        RunConsoleCommand("recam_" .. name, tostring(value))
    end
end, nil, "Camcorder: set its clock to the time of the PC")

--
-- Once per frame
--

-- Local time as seconds since 1970.
local function Clock()
    local now = os.time()
    local utc = os.date("!*t", now)
    utc.isdst = os.date("*t", now).isdst
    return now + os.difftime(now, os.time(utc))
end

local sky, skyChecked = false, 0

local function Outdoors(eye)
    if RealTime() - skyChecked > 0.25 then
        skyChecked = RealTime()
        sky = util.TraceLine({ start = eye, endpos = eye + Vector(0, 0, 32768), mask = MASK_SOLID_BRUSHONLY }).HitSky
    end
    return sky
end

-- A hit that the module cannot see from the speeds, 0 to 1: lost health, and
-- being thrown (a blast). `air` is the velocity of the player or the vehicle.
local HEALTH = 60 -- lost at once by the hardest hit
local THROWN, HARDEST = 4, 16 -- more speed at once [m/s]
local lastHealth, lastAir, lastVehicle

local function Impact(ply, vehicle, air, dt)
    local health, hit = ply:Health(), 0
    -- Drowning is no hit.
    if lastHealth and ply:WaterLevel() < 3 then hit = (lastHealth - health) / HEALTH end
    -- Getting in and out of a vehicle is none either, and jumping goes up.
    if lastAir and lastVehicle == vehicle then
        local more = (air:Length2D() - lastAir:Length2D()) * RECAM.METRES - 60 * dt
        hit = math.max(hit, (more - THROWN) / (HARDEST - THROWN))
    end
    lastHealth, lastAir, lastVehicle = health, air, vehicle
    return math.Clamp(hit, 0, 1)
end

local function Flag(v) return v and 1 or 0 end

-- `lever` is the zoom lever, -1 to 1; `recording` and `tape` are those of the weapon.
function RECAM.Step(ply, aim, dt, lever, recording, tape)
    if not RECAM.Running() then return end
    if RealTime() - lastStep > 0.5 then
        recamcorder.Rest()
        RECAM.Night.Reset()
        RECAM.Motion.Reset()
        lastHealth, lastAir = nil, nil
    end
    local velocity = ply:GetVelocity()
    local vehicle = ply:GetVehicle()
    local air = IsValid(vehicle) and vehicle:GetVelocity() or velocity
    local speed = air:Length() * RECAM.METRES
    local facing = speed > 0.1 and air:GetNormalized():Dot(ply:GetAimVector()) or 0
    -- Source counts pitch down and yaw to the left.
    local new, err = recamcorder.Step(dt, -aim.p, -aim.y,
        velocity:Length2D() * RECAM.METRES, -velocity.z * RECAM.METRES, Flag(ply:OnGround()),
        speed, facing, Flag(ply:WaterLevel() >= 3), Flag(Outdoors(ply:EyePos())),
        lever, Flag(recording), tape, Clock(), Impact(ply, vehicle, air, dt),
        Flag(RECAM.Focus.MakesRoom()))
    if not new then
        RECAM.Say(err)
        return
    end
    out, lastStep = new, RealTime()
    return out
end

-- The camcorder was put away.
function RECAM.PutAway()
    if not out then return end
    out, lastStep = nil, -100
    recamcorder.Rest()
end
