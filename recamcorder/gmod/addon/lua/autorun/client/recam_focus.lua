-- The game's side of the autofocus and the lens. What the lens does is decided
-- in the module; here it gets to know the scene, and the picture is blurred by
-- its depth (materials/recamcorder/focus.vmt) and goes through the lens
-- (lens.vmt). The noise is added to the picture for the tape (noise.vmt). The shaders are in recamcorder/gmod/shaders.

RECAM = RECAM or {}
RECAM.Focus = {}

local METRES = 0.01905 -- per unit

-- The depth buffer ends here; it counts as infinity.
local FAR = 4000 * METRES
-- Largest radius of the blur on the screen, in screen widths.
local LARGEST = 0.03
-- Points of the autofocus, right and up: PROBES in recamcorder/core/src/camera/focus.rs.
local AIM = { { 0, 0 }, { -1, 0 }, { 1, 0 }, { 0, -1 }, { 0, 1 }, { -0.6, -0.6 }, { 0.6, -0.6 }, { -0.6, 0.6 }, { 0.6, 0.6 } }

local nextLook = 0

function RECAM.Focus.Update(ply, origin, angles, state)
    local now = RealTime()
    if state.blur <= 0 and not RECAM.Setting("af"):GetBool() then return end
    if now < nextLook and nextLook - now < 1 then return end
    nextLook = now + 0.05
    local size = math.tan(math.rad(state.fov) / 2) * state.af_reach
    local forward, right, up = angles:Forward(), angles:Right(), angles:Up()
    local filter, points = { ply, ply:GetVehicle() }, {}
    for i, aim in ipairs(AIM) do
        local tr = util.TraceLine({
            start = origin,
            endpos = origin + (forward + right * (aim[1] * size) + up * (aim[2] * size)) * (FAR / METRES),
            filter = filter, mask = MASK_SHOT,
        })
        local metres, level = 0, 0 -- the sky and what is too far to see
        if tr.Hit and not tr.HitSky then
            local light = render.GetLightColor(tr.HitPos + tr.HitNormal * 2)
            metres, level = math.max(tr.Fraction * FAR, 0.05), light.x * 0.3 + light.y * 0.59 + light.z * 0.11
        end
        points[i * 2 - 1], points[i * 2] = metres, level
    end
    recamcorder.SetProbes(unpack(points))
end

local function Blurs()
    local state = RECAM.State()
    return state and state.blur > 0 and state or nil
end

hook.Add("NeedsDepthPass", "Recam_Focus", function()
    if Blurs() then return true end
end)

local function Load(name)
    local material
    return function()
        material = material or Material("recamcorder/" .. name)
        return not material:IsError() and material or nil
    end
end
local Focus, Lens, Noise = Load("focus"), Load("lens"), Load("noise")
local Spots, Spread = Load("glow"), Load("glow_spread")

--
-- Light above white
--
-- The game draws into 8 bits, which end at white. While the camcorder films, the
-- scene is drawn darker than it is recorded, so that brighter light has room
-- there; the lens turns it up again. The engine applies the scale in its own
-- shaders before the picture is cut off, but only with HDR. Its automatic
-- exposure is out of action then: that of the camcorder takes its place.

local HDR = CreateClientConVar("recam_hdr", "3", true, false,
    "Camcorder: room for light above white in stops, 0 = cut it off; needs an HDR map", 0, 4)

-- Night vision has a gain of its own, which is measured in the picture.
function RECAM.Focus.MakesRoom()
    return HDR:GetInt() > 0 and render.GetHDREnabled() == true and not RECAM.Setting("night"):GetBool() and Lens() ~= nil
end

-- The scale that was asked for in this frame, and the one that the scene was drawn with.
local asked, drawn

hook.Add("RenderScene", "Recam_Room", function()
    local before = asked
    asked, drawn = nil, nil
    if RECAM.Filming() and RECAM.Focus.MakesRoom() then
        -- As much room at every exposure, and the dark parts are equally fine.
        asked = RECAM.State().gain / 2 ^ HDR:GetInt()
        render.SetGoalToneMappingScale(asked)
        render.ResetToneMappingScale(asked)
    elseif before then
        -- From here the engine finds its own way.
        render.ResetToneMappingScale(1)
    end
end)

-- The engine has the last word on the scale, so look at it while it draws.
hook.Add("PostDrawTranslucentRenderables", "Recam_Room", function(depth, sky)
    if asked and not depth and not sky then drawn = render.GetToneMappingScaleLinear().x end
end)

-- What brings the picture up to the exposure of the recording, or nil if it is cut off at white.
function RECAM.Focus.Room()
    if not asked then return end
    return RECAM.State().gain / math.max(drawn or asked, 1e-4)
end

function RECAM.Focus.RoomText()
    if not asked then
        return string.format("cut off (recam_hdr %d, HDR of the game and the map %s)", HDR:GetInt(), render.GetHDREnabled() and "on" or "off")
    end
    return string.format("kept up to %.1f x white (scale asked for %.4f, drawn with %s)", RECAM.Focus.Room(), asked,
        drawn and string.format("%.4f", drawn) or "?")
end

-- How far the iris is closed for its corners, 0 = the round lens cuts them, 1 = sharp.
local function Closed(iris) return math.Clamp((1 - iris) / 0.4, 0, 1) end

-- The shape that the blades of the iris leave (Edge in recam_focus.hlsl): two make
-- a diamond, more a polygon whose sides are 1 from the middle. Wide open, the
-- round lens cuts the upper and lower corner of the diamond a little, and all of
-- the polygon's. Returns the radius of that, and the size at which the shape has
-- the area of a circle.
local TALL, BLUNT, STEPS = 1.27, 0.8, 64
local function Blades(iris, blades)
    local least, most = 1.16, TALL
    if blades > 2 then least, most = 1, 1 / math.cos(math.pi / blades) end
    local corner = least + (most - least) * Closed(iris)
    local area = 0
    for i = 1, STEPS do
        local edge
        if blades > 2 then
            -- Half a side of the polygon is like all others.
            edge = 1 / math.cos((i - 0.5) / STEPS * math.pi / blades)
        else
            local x, y = math.cos(2 * math.pi * i / STEPS), math.sin(2 * math.pi * i / STEPS)
            edge = math.min(1 / (math.abs(x) + math.abs(y) / TALL), BLUNT / math.max(-x, 0.001))
        end
        area = area + math.min(edge, corner) ^ 2 / STEPS
    end
    return corner, 1 / math.sqrt(area)
end

-- The same for the glare of a polygon (recam_glow.hlsl), whose corners are always
-- soft: how much it differs from a circle, and the radius of its corners in rows.
-- It is as large as the diamond.
local SOFT, ROUND = 0.56, 8.6
local function GlareShape(iris, blades)
    if blades <= 2 then return 0, 0 end
    local soft, area = SOFT * Closed(iris), 0
    for i = 1, STEPS do
        local side = math.cos((i - 0.5) / STEPS * math.pi / blades) / math.cos(math.pi / blades)
        area = area + (1 + (side - 1) * soft) ^ -2 / STEPS
    end
    return soft, ROUND / math.sqrt(area)
end

-- Blurs what is on the screen. Called before the tape takes the picture.
function RECAM.Focus.Draw(showDepth)
    local state, material = Blurs(), Focus()
    if not state or not material then return end
    local w, h = ScrW(), ScrH()
    render.UpdateScreenEffectTexture()
    material:SetTexture("$basetexture", render.GetScreenEffectTexture())
    material:SetTexture("$texture1", render.GetResolvedFullFrameDepth())
    -- `blur` is a diameter in widths of the 4:3 picture.
    material:SetFloat("$c0_x", state.blur / 2 * (4 / 3) / (w / h))
    -- The shader counts from the end of the depth buffer.
    material:SetFloat("$c0_y", math.max(state.focus - 1 / FAR, 0))
    material:SetFloat("$c0_z", LARGEST)
    material:SetFloat("$c0_w", 1 / FAR)
    material:SetFloat("$c1_x", w / h)
    material:SetFloat("$c1_y", 1 / w)
    material:SetFloat("$c1_z", showDepth and 1 or 0)
    local corner, size = Blades(state.iris, state.iris_blades)
    material:SetFloat("$c1_w", corner)
    material:SetFloat("$c2_x", size)
    material:SetFloat("$c2_y", state.iris_blades)
    material:SetFloat("$c2_z", RECAM.Focus.Room() and 1 or 0)
    render.SetMaterial(material)
    render.DrawScreenQuad()
end

-- The noise changes 60 times a second, not with every frame of the game.
function RECAM.FieldSeed()
    local field = math.floor(RealTime() * 60) % 997
    return field * 0.7548777 % 1, field * 0.5698403 % 1
end

local GLOW_W, GLOW_H = 160, 120

local function GlowPass(material, name, source, spread, state)
    local target = GetRenderTargetEx("recam_glow_" .. name .. "_v1", GLOW_W, GLOW_H, RT_SIZE_LITERAL, MATERIAL_RT_DEPTH_NONE,
        bit.bor(4, 8, 256, 512), 0, IMAGE_FORMAT_BGRA8888)
    material:SetTexture("$basetexture", source)
    material:SetFloat("$c0_x", GLOW_W)
    material:SetFloat("$c0_y", GLOW_H)
    material:SetFloat("$c0_z", spread)
    material:SetFloat("$c0_w", ScrW() / ScrH())
    local soft, radius = GlareShape(state.iris, state.iris_blades)
    material:SetFloat("$c1_x", state.iris_blades)
    material:SetFloat("$c1_y", soft)
    material:SetFloat("$c1_z", radius)
    material:SetFloat("$c1_w", RECAM.Focus.Room() and 1 or 0)
    render.PushRenderTarget(target, 0, 0, GLOW_W, GLOW_H)
        render.SetMaterial(material)
        render.DrawScreenQuad()
    render.PopRenderTarget()
    return target
end

-- The glare of `picture`, small. Returns nil if it cannot be drawn.
local function DrawGlow(picture, state)
    -- Two materials: the settings of one may only be read when the frame is drawn.
    local spots, spread = Spots(), Spread()
    if not spots or not spread then return end
    return GlowPass(spread, "spread", GlowPass(spots, "spots", picture, 0, state), 1, state)
end

-- Part of the light that the lens scatters, for the 0.3 in recam_lens.hlsl. With
-- the real strength of the light it is that of everything, not only of bright spots.
local SCATTER = 0.2

-- The lens and the gain, after the blur. Night vision has a gain of its own.
function RECAM.Focus.DrawLens()
    local state, material = RECAM.State(), Lens()
    if not state or not material then return end
    local filmed, aspect = RECAM.Filmed()
    local room = RECAM.Focus.Room()
    local tone = render.GetToneMappingScaleLinear()
    render.SetToneMappingScaleLinear(Vector(1, 1, 1))
    render.UpdateScreenEffectTexture()
    local picture = render.GetScreenEffectTexture()
    local glow = state.glare > 0 and DrawGlow(picture, state)
    material:SetTexture("$basetexture", picture)
    material:SetTexture("$texture1", glow or picture)
    material:SetFloat("$c0_x", state.distortion)
    material:SetFloat("$c0_y", state.vignette)
    material:SetFloat("$c0_z", (state.night or room) and 1 or state.gain)
    material:SetFloat("$c1_x", glow and state.glare * (room and SCATTER or 1) or 0)
    material:SetFloat("$c1_y", state.smear_length)
    material:SetFloat("$c1_z", state.smear)
    material:SetFloat("$c1_w", state.digital)
    material:SetFloat("$c2_x", filmed)
    material:SetFloat("$c2_y", aspect)
    material:SetFloat("$c2_z", state.smear_threshold)
    material:SetFloat("$c2_w", room or 0)
    render.SetMaterial(material)
    render.DrawScreenQuad()
    -- What others draw from here on comes on top of the finished picture.
    if room then tone = Vector(state.gain, tone.y, tone.z) end
    render.SetToneMappingScaleLinear(tone)
end

-- Copies the part u0 to u1 of `source` into `target` and adds the noise of the
-- sensor, one value per pixel of the target. Returns false if there is none to
-- add; then nothing was drawn.
function RECAM.Focus.DrawNoise(target, width, height, source, u0, u1)
    local state = RECAM.State()
    if not state then return false end
    local most, average, night = RECAM.Night.Noise(state)
    if night <= 0 and (state.night or state.noise <= 0) then return false end
    local material = Noise()
    if not material then return false end
    material:SetTexture("$basetexture", source)
    material:SetTexture("$texture1", average)
    local x, y = RECAM.FieldSeed()
    material:SetFloat("$c0_x", x)
    material:SetFloat("$c0_y", y)
    material:SetFloat("$c0_z", state.noise)
    material:SetFloat("$c0_w", night)
    material:SetFloat("$c1_x", width)
    material:SetFloat("$c1_y", height)
    material:SetFloat("$c1_z", u0)
    material:SetFloat("$c1_w", u1)
    material:SetFloat("$c2_x", RECAM.Night.LEAST)
    material:SetFloat("$c2_y", most)
    material:SetFloat("$c2_z", RECAM.Night.AIM)
    render.PushRenderTarget(target, 0, 0, width, height)
        render.SetMaterial(material)
        render.DrawScreenQuad()
    render.PopRenderTarget()
    return true
end
