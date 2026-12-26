-- The camcorder's lamps, and the sensor for night vision: materials/recamcorder/night.vmt (from
-- recamcorder/gmod/shaders) turns the picture up until it is bright enough,
-- which also brings up the noise (noise.vmt). In daylight it cannot turn down far enough
-- and the picture burns out, as on a real one. The brightness is measured on the
-- GPU here, since the module sees the picture only after it was coloured.

RECAM = RECAM or {}
RECAM.Night = {}

-- The gain that is left in full light, the most there is, and the brightness it aims at.
local LEAST, MOST, AIM = 2.4, 60, 0.17
RECAM.Night.LEAST, RECAM.Night.AIM = LEAST, AIM
-- How often the brightness is measured [s], and how much of it is new each time.
local MEASURE, NEW = 0.04, 0.2

local nextMeasure = 0
-- Set until the brightness of the picture was measured once.
local fresh = true

function RECAM.Night.Reset() fresh = true end

cvars.AddChangeCallback("recam_night", RECAM.Night.Reset, "Recam_Night")
cvars.AddChangeCallback("recam_ae_whole", RECAM.Night.Reset, "Recam_Night")

-- A lamp next to the lens. Only this player's game has it.
local function Lamp(reach, angle, colour)
    local lamp
    local function Off()
        if IsValid(lamp) then lamp:Remove() end
        lamp = nil
    end
    return function(origin, angles, brightness)
        if not origin or brightness <= 0 then return Off() end
        if not IsValid(lamp) then
            lamp = ProjectedTexture()
            if not IsValid(lamp) then return end
            lamp:SetTexture("effects/flashlight/soft")
            lamp:SetFarZ(reach)
            lamp:SetNearZ(4)
            lamp:SetFOV(angle)
            lamp:SetColor(colour)
            -- It is next to the lens, so its shadows are hidden behind what casts them.
            lamp:SetEnableShadows(false)
        end
        lamp:SetPos(origin)
        lamp:SetAngles(angles)
        lamp:SetBrightness(brightness)
        lamp:Update()
    end
end
local Infrared = Lamp(700, 75, color_white)
-- A small halogen bulb.
local Light = Lamp(525, 65, Color(255, 226, 184))

function RECAM.Night.Update(origin, angles, state)
    Infrared(origin, angles, 1.1 * state.infrared)
    -- Night vision sees the video light too.
    Light(origin, angles, 1.6 * state.light)
end

-- The camcorder was put away.
hook.Add("Think", "Recam_Night", function()
    if not RECAM.State() then
        Infrared()
        Light()
    end
end)

--
-- Drawing
--

local shrinkMaterial, blendMaterial, night

local function Target(size)
    return GetRenderTargetEx("recam_night_" .. size, size, size, RT_SIZE_LITERAL, MATERIAL_RT_DEPTH_NONE,
        bit.bor(4, 8, 256, 512), 0, IMAGE_FORMAT_BGRA8888)
end

-- `u` and `v` are the edges of the part that is taken, left and top; 0 = all.
local function Shrink(texture, target, size, material, alpha, u, v)
    render.PushRenderTarget(target, 0, 0, size, size)
    -- The alpha of the screen is almost nothing, which would keep the last step from blending.
    if alpha == 255 then render.Clear(0, 0, 0, 255) end
    render.OverrideAlphaWriteEnable(true, false)
    cam.Start2D()
        material:SetTexture("$basetexture", texture)
        surface.SetMaterial(material)
        surface.SetDrawColor(255, 255, 255, alpha)
        surface.DrawTexturedRectUV(0, 0, size, size, u, v, 1 - u, 1 - v)
    cam.End2D()
    render.OverrideAlphaWriteEnable(false)
    render.PopRenderTarget()
end

-- Shrinks the picture to a few pixels, which follow it slowly.
local function Measure(texture)
    if not shrinkMaterial then
        shrinkMaterial = CreateMaterial("recam_shrink_v1", "UnlitGeneric",
            { ["$basetexture"] = "_rt_FullFrameFB", ["$ignorez"] = "1" })
        blendMaterial = CreateMaterial("recam_blend_v1", "UnlitGeneric",
            { ["$basetexture"] = "_rt_FullFrameFB", ["$ignorez"] = "1", ["$translucent"] = "1", ["$vertexalpha"] = "1", ["$vertexcolor"] = "1" })
    end
    -- The spot is the middle fifth of the filmed picture, as in recamcorder/core/src/engine.rs.
    local u, v = 0, 0
    if not RECAM.Setting("ae_whole"):GetBool() then u, v = 0.5 - RECAM.Filmed() / 10, 0.4 end
    for _, size in ipairs({ 256, 128, 64, 32, 16 }) do
        local target = Target(size)
        Shrink(texture, target, size, shrinkMaterial, 255, u, v)
        texture, u, v = target, 0, 0
    end
    Shrink(texture, Target(8), 8, blendMaterial, fresh and 255 or 255 * NEW, 0, 0)
    fresh = false
end

local function Most() return math.max(MOST * RECAM.Setting("night_gain"):GetFloat() / 100, LEAST) end

-- For the noise, which is added later (RECAM.Focus.DrawNoise): the most gain,
-- the measured picture, and the strength of the noise, 0 by day.
function RECAM.Night.Noise(state)
    return Most(), Target(8), state.night and RECAM.Setting("night_noise"):GetFloat() / 100 or 0
end

-- Called after the lens (recam_focus.lua) and before the tape.
function RECAM.Night.Draw()
    local state = RECAM.State()
    if not state or not state.night then return end
    night = night or Material("recamcorder/night")
    if night:IsError() then return end
    local tone = render.GetToneMappingScaleLinear()
    render.SetToneMappingScaleLinear(Vector(1, 1, 1))
    render.UpdateScreenEffectTexture()
    local picture = render.GetScreenEffectTexture()
    if fresh or RealTime() >= nextMeasure then
        nextMeasure = RealTime() + MEASURE
        Measure(picture)
    end
    night:SetTexture("$basetexture", picture)
    night:SetTexture("$texture1", Target(8))
    night:SetFloat("$c0_x", LEAST)
    night:SetFloat("$c0_y", Most())
    night:SetFloat("$c0_z", AIM)
    local x, y = RECAM.FieldSeed()
    night:SetFloat("$c1_x", x)
    night:SetFloat("$c1_y", y)
    night:SetFloat("$c1_z", ScrW() / ScrH())
    render.SetMaterial(night)
    render.DrawScreenQuad()
    render.SetToneMappingScaleLinear(tone)
end
