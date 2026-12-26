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

-- The two blades of the iris leave a diamond (Edge in recam_focus.hlsl). Wide
-- open, the round lens cuts its upper and lower corner a little. Returns the
-- radius of that, and the size at which the shape has the area of a circle.
local TALL, BLUNT, STEPS = 1.27, 0.8, 64
local function Blades(iris)
    local corner = 1.16 + (TALL - 1.16) * math.Clamp((1 - iris) / 0.4, 0, 1)
    local area = 0
    for i = 1, STEPS do
        local x, y = math.cos(2 * math.pi * i / STEPS), math.sin(2 * math.pi * i / STEPS)
        local edge = math.min(1 / (math.abs(x) + math.abs(y) / TALL), corner, BLUNT / math.max(-x, 0.001))
        area = area + edge ^ 2 / STEPS
    end
    return corner, 1 / math.sqrt(area)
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
    local corner, size = Blades(state.iris)
    material:SetFloat("$c1_w", corner)
    material:SetFloat("$c2_x", size)
    render.SetMaterial(material)
    render.DrawScreenQuad()
end

-- The noise changes 60 times a second, not with every frame of the game.
function RECAM.FieldSeed()
    local field = math.floor(RealTime() * 60) % 997
    return field * 0.7548777 % 1, field * 0.5698403 % 1
end

local GLOW_W, GLOW_H = 160, 120

local function GlowPass(material, name, source, spread)
    local target = GetRenderTargetEx("recam_glow_" .. name .. "_v1", GLOW_W, GLOW_H, RT_SIZE_LITERAL, MATERIAL_RT_DEPTH_NONE,
        bit.bor(4, 8, 256, 512), 0, IMAGE_FORMAT_BGRA8888)
    material:SetTexture("$basetexture", source)
    material:SetFloat("$c0_x", GLOW_W)
    material:SetFloat("$c0_y", GLOW_H)
    material:SetFloat("$c0_z", spread)
    material:SetFloat("$c0_w", ScrW() / ScrH())
    render.PushRenderTarget(target, 0, 0, GLOW_W, GLOW_H)
        render.SetMaterial(material)
        render.DrawScreenQuad()
    render.PopRenderTarget()
    return target
end

-- The glare of `picture`, small. Returns nil if it cannot be drawn.
local function DrawGlow(picture)
    -- Two materials: the settings of one may only be read when the frame is drawn.
    local spots, spread = Spots(), Spread()
    if not spots or not spread then return end
    return GlowPass(spread, "spread", GlowPass(spots, "spots", picture, 0), 1)
end

-- The lens and the gain, after the blur. Night vision has a gain of its own.
function RECAM.Focus.DrawLens()
    local state, material = RECAM.State(), Lens()
    if not state or not material then return end
    local filmed, aspect = RECAM.Filmed()
    local tone = render.GetToneMappingScaleLinear()
    render.SetToneMappingScaleLinear(Vector(1, 1, 1))
    render.UpdateScreenEffectTexture()
    local picture = render.GetScreenEffectTexture()
    local glow = state.glare > 0 and DrawGlow(picture)
    material:SetTexture("$basetexture", picture)
    material:SetTexture("$texture1", glow or picture)
    material:SetFloat("$c0_x", state.distortion)
    material:SetFloat("$c0_y", state.vignette)
    material:SetFloat("$c0_z", state.night and 1 or state.gain)
    material:SetFloat("$c1_x", glow and state.glare or 0)
    material:SetFloat("$c1_y", state.smear_length)
    material:SetFloat("$c1_z", state.smear)
    material:SetFloat("$c1_w", state.digital)
    material:SetFloat("$c2_x", filmed)
    material:SetFloat("$c2_y", aspect)
    material:SetFloat("$c2_z", state.smear_threshold)
    render.SetMaterial(material)
    render.DrawScreenQuad()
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
