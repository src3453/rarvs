-- Shade where surfaces are close to each other (SSAO), and the light that they throw
-- on each other (SSGI), both from what the screen shows. An add-on of its own: it needs
-- neither reCamcorder nor a module. With reCamcorder it comes before the lens, and may
-- be there for the camcorder only. The shaders are recam_ssao*.hlsl in
-- recamcorder/gmod/shaders.

RECAM_SSAO = RECAM_SSAO or {}

local function Var(name, default, help, min, max)
    return CreateClientConVar("recam_" .. name, default, true, false, "SSAO: " .. help, min, max)
end
local Mode = Var("ssao", "1", "0 = off, 1 = only through the camcorder (always if reCamcorder is not installed), 2 = always", 0, 2)
local Shade = Var("ssao_strength", "100", "strength of the shade in percent", 0, 300)
local Radius = Var("ssao_radius", "48", "how far apart surfaces shade each other, in units", 4, 200)
local Light = Var("ssgi", "0", "strength of the light that surfaces throw on each other in percent, 0 = off", 0, 300)
local LightRadius = Var("ssgi_radius", "160", "how far that light reaches, in units", 16, 600)
local Full = Var("ssao_full", "0", "1 = look for the shade in every pixel, 0 = at half the resolution", 0, 1)
local Late = Var("ssao_late", "0", "1 = after the whole scene, also over glass, smoke and the weapon; try it if the shade lags behind", 0, 1)
local Show = Var("ssao_show", "0", "for tests: 1 = only the shade, 2 = only the light", 0, 2)

local FAR = 4000 -- units; the depth buffer ends here
-- Things near the end of the reach hardly count, so look further than that.
local FURTHER = 1.46
-- Furthest on the screen, in picture heights.
local MOST, MOST_LIGHT = 0.25, 0.5

local function Load(name)
    local material
    return function()
        material = material or Material("recam_ssao/" .. name)
        return not material:IsError() and material or nil
    end
end
-- One material for each pass: the settings of one may only be read when the frame is drawn.
local NAMES = { "normal", "seen", "seen_blur", "light", "light_blur", "light_smooth", "mix" }
local Get = {}
for _, name in ipairs(NAMES) do Get[name] = Load(name) end

local function Materials()
    local all = {}
    for _, name in ipairs(NAMES) do
        all[name] = Get[name]()
        if not all[name] then return end
    end
    return all
end

function RECAM_SSAO.Active()
    local mode = Mode:GetInt()
    if mode == 0 or Shade:GetFloat() <= 0 and Light:GetFloat() <= 0 then return false end
    -- RECAM is reCamcorder.
    return mode == 2 or not (RECAM and RECAM.Filming) or RECAM.Filming()
end

hook.Add("NeedsDepthPass", "Recam_SSAO", function()
    if RECAM_SSAO.Active() then return true end
end)

--
-- Drawing
--

local function Target(name, width, height)
    return GetRenderTargetEx("recam_ssao_" .. name .. "_" .. width .. "x" .. height, width, height, RT_SIZE_LITERAL,
        MATERIAL_RT_DEPTH_NONE, bit.bor(4, 8, 256, 512), 0, IMAGE_FORMAT_RGBA16161616F)
end

local PARTS = { "x", "y", "z", "w" }

local function Set(material, textures, ...)
    for i, texture in ipairs(textures) do
        material:SetTexture(i == 1 and "$basetexture" or "$texture" .. i - 1, texture)
    end
    for row, values in ipairs({ ... }) do
        for i, part in ipairs(PARTS) do material:SetFloat("$c" .. row - 1 .. "_" .. part, values[i] or 0) end
    end
end

local function Pass(name, width, height, material, ...)
    local target = Target(name, width, height)
    Set(material, ...)
    render.PushRenderTarget(target, 0, 0, width, height)
        render.SetMaterial(material)
        render.DrawScreenQuad()
    render.PopRenderTarget()
    return target
end

-- The weapon in the hands is in the depth, too, and would leave a shade on the walls far
-- behind it. How far it reaches at most, 0 if there is none. The camcorder hides it.
local HELD = 64
local function Held()
    local ply = LocalPlayer()
    if not IsValid(ply) or ply:ShouldDrawLocalPlayer() or GetViewEntity() ~= ply or not IsValid(ply:GetActiveWeapon()) then return 0 end
    return RECAM and RECAM.Filming and RECAM.Filming() and 0 or HELD
end

-- `fov` is horizontal, for the whole screen. `fog` has the start and the end in units, or is nil.
local function Draw(fov, fog)
    local all = Materials()
    if not all then return end
    local w, h = ScrW(), ScrH()
    local halfW, halfH = math.floor(w / 2), math.floor(h / 2)
    local right = math.tan(math.rad(fov) / 2)
    local view = { 1 / w, 1 / h, right, right * h / w }
    local shade, light = Shade:GetFloat() / 100, Light:GetFloat() / 100
    local held = Held()

    -- The scene goes on after this and must find everything as it was.
    cam.Start2D()
    render.OverrideDepthEnable(true, false)
    render.UpdateScreenEffectTexture()
    local picture, depth = render.GetScreenEffectTexture(), render.GetResolvedFullFrameDepth()

    local normals = Pass("normal", w, h, all.normal, { depth }, view)
    local seen, shining = normals, normals
    if shade > 0 then
        local sw, sh = halfW, halfH
        if Full:GetBool() then sw, sh = w, h end
        seen = Pass("found", sw, sh, all.seen, { picture, depth, normals }, view, { Radius:GetFloat() * FURTHER, MOST, held })
        seen = Pass("seen", w, h, all.seen_blur, { seen, depth, normals }, view, { 1 / sw, 1 / sh, 1 })
    end
    if light > 0 then
        shining = Pass("shining", halfW, halfH, all.light, { picture, depth, normals }, view, { LightRadius:GetFloat() * FURTHER, MOST_LIGHT, held })
        shining = Pass("light", w, h, all.light_blur, { shining, depth, normals }, view, { 1 / halfW, 1 / halfH, 1 })
        -- Fewer directions than it needs; this takes the mean of more of them.
        shining = Pass("smooth", w, h, all.light_smooth, { shining, depth, normals }, view, { 1 / w, 1 / h, 4 })
    end
    Set(all.mix, { picture, seen, shining, depth }, { shade, light, Show:GetInt() },
        fog and { fog[1] / FAR, fog[2] / FAR } or {})
    render.SetMaterial(all.mix)
    render.DrawScreenQuad()

    render.OverrideDepthEnable(false, false)
    cam.End2D()
end

-- The view of this frame: false until it was drawn.
local waiting, fov, fog = false, nil, nil

hook.Add("RenderScene", "Recam_SSAO", function()
    waiting, fov, fog = RECAM_SSAO.Active(), nil, nil
end)

-- Glass, smoke and lamps come after this, and the weapon in the hands. They cast no
-- shade of this kind.
hook.Add("PostDrawOpaqueRenderables", "Recam_SSAO", function(depth, sky, sky3d)
    -- Mirrors, screens and the water have a target of their own.
    if not waiting or depth or sky or sky3d or render.GetRenderTarget() then return end
    fov = render.GetViewSetup(true).fov
    -- Later on the fog cannot be asked for any more.
    if render.GetFogMode() ~= MATERIAL_FOG_NONE then
        local first, last = render.GetFogDistances()
        if last > first then fog = { first, last } end
    end
    -- The glare of the game would make the tests brighter.
    if Late:GetBool() or Show:GetInt() > 0 then return end
    waiting = false
    Draw(fov, fog)
end)

-- What was not possible before the glass is done here. Called by reCamcorder ahead of its lens.
function RECAM_SSAO.Finish()
    if not waiting then return end
    waiting = false
    Draw(fov or render.GetViewSetup().fov, fog)
end
hook.Add("RenderScreenspaceEffects", "Recam_SSAO", RECAM_SSAO.Finish)

--
-- Settings
--

hook.Add("PopulateToolMenu", "Recam_SSAO", function()
    local language = GetConVar("gmod_language")
    local function T(ja, en) return language and language:GetString() == "ja" and ja or en end
    spawnmenu.AddToolMenuOption("Utilities", "reCamcorder", "recam_ssao", T("SSAO / SSGI", "SSAO / SSGI"), "", "", function(panel)
        local box = panel:ComboBox(T("使う場面", "Use it"), "recam_ssao")
        box:SetSortItems(false)
        for i, text in ipairs({ T("使わない", "Never"), T("カムコーダーのときだけ", "Through the camcorder only"), T("常に", "Always") }) do
            box:AddChoice(text, i - 1)
        end
        panel:ControlHelp(T("reCamcorder が入っていなければ、「カムコーダーのときだけ」でも常に効く。",
            "Without reCamcorder the second choice means always, too."))
        panel:Help(T("影 (SSAO)", "Shade (SSAO)"))
        panel:NumSlider(T("強さ (%)", "Strength (%)"), "recam_ssao_strength", 0, 300, 0)
        panel:NumSlider(T("届く距離 (ユニット)", "Reach (units)"), "recam_ssao_radius", 4, 200, 0)
        panel:CheckBox(T("全画素で探す (重い)", "Look in every pixel (slower)"), "recam_ssao_full")
        panel:Help(T("照り返し (SSGI)", "Bounced light (SSGI)"))
        panel:NumSlider(T("強さ (%)", "Strength (%)"), "recam_ssgi", 0, 300, 0)
        panel:NumSlider(T("届く距離 (ユニット)", "Reach (units)"), "recam_ssgi_radius", 16, 600, 0)
        panel:ControlHelp(T("画面に映っている面の色が、近くの面に移る。0 % で切れて、その分軽くなる。画面の外の物からは届かない。",
            "The colour of what is in the picture shines on what is near it. 0 % switches it off and saves its time. Nothing comes from outside the picture."))
        panel:CheckBox(T("最後に掛ける (影が遅れて付いてくるとき)", "Draw it last (if the shade lags behind)"), "recam_ssao_late")
        local show = panel:ComboBox(T("確認用の表示", "Show for tests"), "recam_ssao_show")
        show:SetSortItems(false)
        for i, text in ipairs({ T("なし", "Nothing"), T("影だけ", "Only the shade"), T("照り返しだけ", "Only the light") }) do
            show:AddChoice(text, i - 1)
        end
    end)
end)
