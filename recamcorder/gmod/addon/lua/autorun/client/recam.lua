-- reCamcorder: sends the game picture through the RARVS tape simulator.
--
-- The simulation is in garrysmod/lua/bin/gmcl_recamcorder_win64.dll. This file only
-- draws: screen -> input target -> (module) -> output target -> screen. The
-- module recognises the two targets by their size and works when the engine
-- switches away from them, so each one has to be bound and drawn into once per
-- frame, input first.

-- Shared with weapon_recamcorder. The module's own table is `recamcorder`.
RECAM = RECAM or {}

local STANDARDS = { "NTSC", "PAL" }
local FORMATS = { "VHS", "S-VHS", "Beta", "Super Beta", "Video8", "Hi8", "DV", "Digital8", "Betacam", "Betacam SP", "U-matic", "U-matic SP", "1-inch Type C", "Hi8 XR", "VHS-C", "S-VHS-C" }

local CV = {}
local function Var(name, default, help, min, max)
    CV[name] = CreateClientConVar(name == "params" and "recam_params" or "recam_tape_" .. name, default, true, false, help, min, max)
end
Var("enable", "0", "Send the picture through the tape", 0, 1)
Var("standard", "0", "0 = NTSC, 1 = PAL", 0, 1)
Var("format", "0", "0 VHS, 1 S-VHS, 2 Beta, 3 Super Beta, 4 Video8, 5 Hi8, 6 DV, 7 Digital8, 8 Betacam, 9 Betacam SP, 10 U-matic, 11 U-matic SP, 12 1-inch Type C, 13 Hi8 XR, 14 VHS-C, 15 S-VHS-C", 0, 15)
Var("wear", "20", "Tape wear", 0, 100)
Var("noise", "20", "Tape noise", 0, 100)
Var("shake", "15", "Transport instability", 0, 100)
Var("fade", "10", "Colour fade", 0, 100)
Var("full", "0", "0 = film the 4:3 centre of the screen, 1 = squeeze the whole screen onto the tape", 0, 1)
Var("hud", "0", "1 = the HUD is on the tape, 0 = the HUD stays clean on top", 0, 1)
Var("params", "", "File in data/recamcorder/ (without .json) whose RARVS parameters override the sliders")

local function Say(message)
    chat.AddText(Color(255, 200, 90), "[reCamcorder] ", color_white, message)
end

RECAM.Say = Say

-- The add-on was called RARVS before: take over the parameter files.
if not file.IsDir("recamcorder", "DATA") then
    file.CreateDir("recamcorder")
    for _, name in ipairs(file.Find("rarvs/*.json", "DATA") or {}) do
        file.Write("recamcorder/" .. name, file.Read("rarvs/" .. name, "DATA") or "")
    end
end

--
-- Module
--

local loaded

local function LoadModule()
    if loaded ~= nil then return loaded end
    loaded = false
    if not (system.IsWindows() and jit.arch == "x64") then
        Say("The module needs the 64-bit Windows version of Garry's Mod.")
        return false
    end
    if not util.IsBinaryModuleInstalled("recamcorder") then
        Say("garrysmod/lua/bin/gmcl_recamcorder_win64.dll is not installed.")
        return false
    end
    local ok, err = pcall(require, "recamcorder")
    if not ok or not recamcorder then
        Say("The module could not be loaded: " .. tostring(err))
        return false
    end
    loaded = true
    return true
end

local function ParamsText()
    local name = CV.params:GetString()
    if name == "" then return "" end
    local text = file.Read("recamcorder/" .. name .. ".json", "DATA")
    if not text then Say("data/recamcorder/" .. name .. ".json was not found.") end
    return text or ""
end

--
-- Targets
--

local function FlatMaterial(name)
    return CreateMaterial(name, "UnlitGeneric", {
        ["$basetexture"] = "_rt_FullFrameFB",
        ["$ignorez"] = "1",
        ["$vertexcolor"] = "0",
        ["$vertexalpha"] = "0",
        ["$translucent"] = "0",
    })
end
local screenMaterial = FlatMaterial("recam_screen_v1")
local halfMaterial = FlatMaterial("recam_half_v1")
local outputMaterial = FlatMaterial("recam_output_v1")

local function Target(kind, width, height)
    return GetRenderTargetEx("recam_" .. kind .. "_" .. width .. "x" .. height, width, height,
        RT_SIZE_LITERAL, MATERIAL_RT_DEPTH_NONE, bit.bor(4, 8, 256, 512), 0, IMAGE_FORMAT_BGRA8888)
end

local running = false
-- Set when starting failed, so that it is not tried again every frame.
local gaveUp = false
local inW, inH, outW, outH
local inputTarget, outputTarget

-- The sliders as the module wants them.
function RECAM.Knobs()
    return string.format(
        '{"standard_index":%d,"format_index":%d,"wear":%.2f,"noise":%.2f,"shake":%.2f,"fade":%.2f}',
        CV.standard:GetInt(), CV.format:GetInt(),
        CV.wear:GetFloat(), CV.noise:GetFloat(), CV.shake:GetFloat(), CV.fade:GetFloat())
end

RECAM.LoadModule = LoadModule
RECAM.ParamsText = ParamsText

local function Apply()
    if not running then return end
    local ok, err = recamcorder.SetKnobs(RECAM.Knobs(), ParamsText())
    if not ok then Say(err) end

    inW, inH, outW, outH = recamcorder.GetSize()
    inputTarget = Target("in", inW, inH)
    outputTarget = Target("out", outW, outH)
end

RECAM.ApplyParams = Apply

function RECAM.Running() return running end

--
-- Drawing
--

local function Blit(target, width, height, material, texture, u0, v0, u1, v1)
    render.PushRenderTarget(target, 0, 0, width, height)
    cam.Start2D()
        material:SetTexture("$basetexture", texture)
        surface.SetMaterial(material)
        surface.SetDrawColor(255, 255, 255, 255)
        surface.DrawTexturedRectUV(0, 0, width, height, u0, v0, u1, v1)
    cam.End2D()
    render.PopRenderTarget()
end

local blankUntil = 0

-- The part of the screen width that is filmed, and width / height of that.
function RECAM.Filmed()
    local aspect = ScrW() / ScrH()
    if CV.full:GetBool() or aspect <= 4 / 3 then return 1, aspect end
    return 4 / 3 / aspect, 4 / 3
end

local function DrawTape()
    local screenW, screenH = ScrW(), ScrH()
    local part = RECAM.Filmed()
    local filmedW = screenW * part
    -- As texture coordinates.
    local u0, u1 = (1 - part) / 2, (1 + part) / 2

    local tone = render.GetToneMappingScaleLinear()
    render.SetToneMappingScaleLinear(Vector(1, 1, 1))
    render.UpdateScreenEffectTexture()

    -- Shrink the picture in two steps where it is large: one bilinear lookup
    -- covers only 2x2 pixels, and what it skips would shimmer on the tape. The
    -- step between has twice the size of the tape's picture, so that the last
    -- one takes the mean of exactly 2x2 pixels in every row.
    local source, material = render.GetScreenEffectTexture(), screenMaterial
    if filmedW > inW * 1.5 then
        local halfW, halfH = inW * 2, inH * 2
        local half = Target("half", halfW, halfH)
        Blit(half, halfW, halfH, screenMaterial, source, u0, 0, u1, 1)
        source, material, u0, u1 = half, halfMaterial, 0, 1
    end
    if not RECAM.Focus.DrawNoise(inputTarget, inW, inH, source, u0, u1) then
        Blit(inputTarget, inW, inH, material, source, u0, 0, u1, 1)
    end

    -- The module replaces the contents when this target is unbound.
    render.PushRenderTarget(outputTarget, 0, 0, outW, outH)
    cam.Start2D()
        surface.SetDrawColor(0, 0, 0, 255)
        surface.DrawRect(outW - 1, outH - 1, 1, 1)
    cam.End2D()
    render.PopRenderTarget()

    cam.Start2D()
        if RealTime() < blankUntil then
            surface.SetDrawColor(0, 0, 0, 255)
            surface.DrawRect(0, 0, screenW, screenH)
        else
            local x = (screenW - filmedW) / 2
            if x > 0 then
                surface.SetDrawColor(0, 0, 0, 255)
                surface.DrawRect(0, 0, screenW, screenH)
            end
            outputMaterial:SetTexture("$basetexture", outputTarget)
            surface.SetMaterial(outputMaterial)
            surface.SetDrawColor(255, 255, 255, 255)
            surface.DrawTexturedRectUV(x, 0, filmedW, screenH, 0, 0, inW / outW, inH / outH)
        end
    cam.End2D()
    render.SetToneMappingScaleLinear(tone)
end

--
-- Camcorder
--

-- The camcorder whose viewfinder the player is looking through, or nil.
local function Camera()
    local ply = LocalPlayer()
    if not IsValid(ply) or not ply:Alive() or ply:ShouldDrawLocalPlayer() then return end
    if GetViewEntity() ~= ply then return end
    local weapon = ply:GetActiveWeapon()
    if IsValid(weapon) and weapon:GetClass() == "weapon_recamcorder" then return weapon end
end

-- True while the camcorder's display replaces the OSD of the parameters.
function RECAM.ShowsDisplay()
    return RECAM.State() ~= nil and RECAM.Setting("osd"):GetInt() ~= 0
end

--
-- Sound
--

-- nil = not tried yet, false = failed
local soundReady

-- The game is silent in the background unless told otherwise.
local function MasterVolume()
    local muted = GetConVar("snd_mute_losefocus")
    if not system.HasFocus() and (not muted or muted:GetBool()) then return 0 end
    return GetConVar("volume"):GetFloat()
end

local listening = false

local function UpdateSound(camera)
    if not camera or not GetConVar("recam_mic"):GetBool() then
        if listening then recamcorder.SetSound(nil) end
        listening = false
        -- Look at the output device again next time; it may have changed.
        if soundReady then soundReady = nil end
        return
    end
    if soundReady == nil then
        local ok, err = recamcorder.StartSound()
        soundReady = ok == true
        if not ok then Say("No microphone: " .. tostring(err)) end
    end
    if not soundReady then return end
    -- The sound stays on only while this is called; a paused game falls silent.
    listening = true
    recamcorder.SetSound(MasterVolume())
end

--
-- On and off
--

local function Stop()
    if not running then return end
    RECAM.PutAway()
    UpdateSound(nil)
    running = false
    recamcorder.Stop()
end

local function Start()
    if not LoadModule() then
        gaveUp = true
        return
    end
    local ok, err = recamcorder.Start()
    if not ok then
        Say(err)
        gaveUp = true
        return
    end
    running = true
    -- The module outlives a map change; forget the display of the last one.
    recamcorder.Rest()
    -- The first field needs a moment; show black instead of an empty target.
    blankUntil = RealTime() + 0.3
    Apply()
    RECAM.ApplyCamera()
end

local function Frame()
    if not running then return end
    DrawTape()
end

-- Whether the picture of this frame goes through the lens.
function RECAM.Filming() return running and Camera() ~= nil and RECAM.State() ~= nil end

hook.Add("RenderScreenspaceEffects", "Recam", function()
    -- The add-on of recamcorder/gmod/ssao, if it is there. Most of the time it is done by now.
    if RECAM_SSAO then RECAM_SSAO.Finish() end
    if running and Camera() then
        RECAM.Focus.TakeLights()
        RECAM.Focus.Draw()
        RECAM.Motion.Draw()
        RECAM.Focus.DrawLens()
        RECAM.Night.Draw()
    end
    if not CV.hud:GetBool() then Frame() end
end)
hook.Add("PostDrawHUD", "Recam", function()
    if CV.hud:GetBool() then Frame() end
end)

-- The module stops by itself on an error; say why, once.
timer.Create("Recam_Watch", 1, 0, function()
    if not running then return end
    local stats = recamcorder.GetStats()
    if not stats.running then
        Say("Stopped: " .. (stats.error or "unknown error"))
        running, gaveUp = false, true
    end
end)

--
-- Settings
--

-- The tape runs while it is switched on and while the camcorder is in use.
local lastWanted = false
hook.Add("Think", "Recam", function()
    local camera = Camera()
    local wanted = camera ~= nil or CV.enable:GetBool()
    if wanted ~= lastWanted then
        lastWanted, gaveUp = wanted, false
    end
    if wanted and not running and not gaveUp then
        Start()
    elseif not wanted then
        Stop()
    end
    if running then
        if not camera then RECAM.PutAway() end
        UpdateSound(camera)
    end
end)

for _, name in ipairs({ "tape_standard", "tape_format", "tape_wear", "tape_noise", "tape_shake", "tape_fade", "params" }) do
    -- A slider sends many values a second; use the last one.
    cvars.AddChangeCallback("recam_" .. name, function()
        timer.Create("Recam_Apply", 0.1, 1, Apply)
    end, "Recam")
end

concommand.Add("recam_tape_toggle", function()
    RunConsoleCommand("recam_tape_enable", CV.enable:GetBool() and "0" or "1")
end, nil, "Switch the tape on or off")

concommand.Add("recam_reload", Apply, nil, "Read the recam_params file again")

concommand.Add("recam_stats", function()
    if not LoadModule() then return end
    local s = recamcorder.GetStats()
    print(string.format("[reCamcorder] running %s, %d pictures in, %d fields simulated (%d dropped), %d shown",
        tostring(s.running), s.captures, s.fields, s.dropped, s.uploads))
    print(string.format("[reCamcorder] field %.2f ms, readback %.3f ms, upload %.3f ms%s",
        s.field_ms, s.capture_ms, s.upload_ms, s.error and (", error: " .. s.error) or ""))
    print(string.format("[reCamcorder] sound: %d streams processed (%d in an unknown format), %.3f ms per block",
        s.sounds, s.unknown_sounds, s.sound_ms))
    print("[reCamcorder] light above white: " .. RECAM.Focus.RoomText())
end, nil, "Print the timings of the tape simulation")

-- The texts of the menus; T comes from recam_params.lua.
hook.Add("PopulateToolMenu", "Recam", function()
    local T = RECAM.T
    local function Combo(panel, label, name, choices)
        local box = panel:ComboBox(label, name)
        box:SetSortItems(false)
        for i, choice in ipairs(choices) do box:AddChoice(choice, i - 1) end
    end

    spawnmenu.AddToolMenuOption("Utilities", "reCamcorder", "recam_tape", T("VHS テープ", "VHS tape"), "", "", function(panel)
        panel:CheckBox(T("画面をテープに通す", "Send the picture through the tape"), "recam_tape_enable")
        Combo(panel, T("テレビ方式", "TV standard"), "recam_tape_standard", STANDARDS)
        Combo(panel, T("テープの種類", "Tape format"), "recam_tape_format", FORMATS)
        panel:NumSlider(T("摩耗", "Wear"), "recam_tape_wear", 0, 100, 0)
        panel:NumSlider(T("ノイズ", "Noise"), "recam_tape_noise", 0, 100, 0)
        panel:NumSlider(T("揺れ", "Shake"), "recam_tape_shake", 0, 100, 0)
        panel:NumSlider(T("退色", "Colour fade"), "recam_tape_fade", 0, 100, 0)
        Combo(panel, T("撮る範囲", "Picture shape"), "recam_tape_full", { T("中央の 4:3", "4:3 centre"), T("画面全体", "Whole screen") })
        panel:CheckBox(T("HUD も記録する", "Record the HUD too"), "recam_tape_hud")
        panel:Button(T("全パラメータを開く", "All parameters..."), "recam_all_params")
        panel:ControlHelp(T("変更は garrysmod/data/recamcorder の .json に保存され、上の設定より優先される。",
            "Changes are kept in a .json file in garrysmod/data/recamcorder and override the settings above."))
        panel:TextEntry(T("パラメータファイル", "Parameter file"), "recam_params")
    end)

    spawnmenu.AddToolMenuOption("Utilities", "reCamcorder", "recam_camcorder", T("カムコーダー", "Camcorder"), "", "", function(panel)
        panel:Help(T("武器 > reCamcorder > reCamcorder。左クリック: REC / STBY、右クリック: ズームイン、リロード: ズームアウト、E + 左クリック: ライト、E + 右クリック: 手振れ補正、E + リロード: ナイトビジョン。テープの設定は「VHS テープ」にある。",
            "Weapons > reCamcorder > reCamcorder. Primary: REC / STBY. Secondary: zoom in. Reload: zoom out. Use + primary: video light. Use + secondary: image stabiliser. Use + reload: night vision. "
            .. "The tape settings are under VHS tape."))
        Combo(panel, T("映す絵", "Picture"), "recam_picture",
            { T("テープに録画した映像", "Recorded on the tape"), T("ファインダー (録画しない)", "Viewfinder (no recording)"), T("映像出力 (録画しない)", "Video output (no recording)") })
        panel:ControlHelp(T("録画しない 2 つでは REC の表示とカウンタだけが動き、映像と音にテープの劣化が出ない。",
            "Without recording only the REC display and the counter run; the tape leaves no trace on picture and sound."))
        panel:NumSlider(T("手ブレ (%)", "Hand shake (%)"), "recam_shake", 0, 200, 0)
        panel:NumSlider(T("衝撃によるテープの乱れ (%)", "Tape disturbed by hits (%)"), "recam_shock", 0, 200, 0)
        panel:NumSlider(T("乱れの残る時間 (%)", "How long that lasts (%)"), "recam_shock_time", 10, 1000, 0)
        panel:ControlHelp(T("高い所からの着地、衝突、ダメージ、爆風で、録画した映像が乱れる。時間は 100 % で最大 1.5 秒ほど、1000 % で 15 秒ほど。",
            "Hard landings, crashes, damage and blasts disturb the recorded picture. 100 % lasts up to 1.5 s, 1000 % up to 15 s."))
        panel:CheckBox(T("手振れ補正", "Image stabiliser"), "recam_steady")
        panel:NumSlider(T("最大ズーム (倍)", "Longest zoom (x)"), "recam_zoom", 1, 40, 0)
        panel:NumSlider(T("デジタルズーム (倍)", "Digital zoom (x)"), "recam_digital_zoom", 1, 20, 0)
        panel:NumSlider(T("広角側の画角", "Field of view, wide end"), "recam_fov", 30, 100, 0)

        panel:Help(T("オートフォーカス", "Autofocus"))
        panel:CheckBox(T("ピントとピンぼけ", "Focus and blur"), "recam_af")
        panel:CheckBox(T("マニュアルフォーカス", "Manual focus"), "recam_mf")
        panel:ControlHelp(T("E + ホイールでピントリングを回す (上で遠く)。回すと自動で入る。「ピントを合わせ直す」で、一度だけオートフォーカスで合わせる。",
            "Use + mouse wheel turns the focus ring (up = farther), and switches this on. \"Focus again\" lets the autofocus work once."))
        panel:NumSlider(T("オートフォーカスの速さ (%)", "Speed of the autofocus (%)"), "recam_af_speed", 10, 500, 0)
        local AREAS = { T("スポット (中央)", "Spot (middle)"), T("画面全体", "Whole picture") }
        Combo(panel, T("ピントを測る範囲", "Focus area"), "recam_af_whole", AREAS)
        panel:NumSlider(T("ぼけの強さ (%)", "Strength of the blur (%)"), "recam_af_blur", 0, 200, 0)
        panel:NumSlider(T("迷いやすさ (%)", "Loses the subject (%)"), "recam_af_hunt", 0, 300, 0)
        panel:ControlHelp(T("0 % では、被写体の距離が変わったときだけピントを探す。",
            "At 0 % it only searches when the distance of the subject changes."))
        panel:Button(T("ピントを合わせ直す", "Focus again"), "recam_focus")

        panel:Help(T("レンズと露出", "Lens and exposure"))
        panel:CheckBox(T("自動露出", "Automatic exposure"), "recam_exposure")
        Combo(panel, T("明るさを測る範囲", "Metering area"), "recam_ae_whole", AREAS)
        local iris = panel:ComboBox(T("絞り", "Iris"), "recam_iris")
        iris:SetSortItems(false)
        for _, stop in ipairs(RECAM.STOPS) do iris:AddChoice(stop == "0" and T("自動", "Automatic") or "F" .. stop, stop) end
        panel:ControlHelp(T("数字が小さいほど開き、ボケが大きくなる。大きいほど奥までピントが合い、暗くなった分を増感で補うのでノイズが増える。自動露出を切ると明るさも絞りで決まる。",
            "Small numbers open it and blur more. Large ones keep more in focus; the amplifier makes up for the light, with noise. Without automatic exposure the iris sets the brightness."))
        local blades = panel:ComboBox(T("絞り羽根", "Iris blades"), "recam_iris_blades")
        blades:SetSortItems(false)
        blades:AddChoice(T("2 枚 (ひし形)", "2 (diamond)"), 2)
        for n = 3, 12 do blades:AddChoice(T(n .. " 枚", tostring(n)), n) end
        panel:ControlHelp(T("ボケとグレアの形。3 枚以上は枚数と同じ数の角を持つ多角形で、絞りを開くと丸くなる。",
            "Shape of the blur and the glare. 3 or more make a polygon with as many corners, which gets round as the iris opens."))
        Combo(panel, T("白より明るい光", "Light above white"), "recam_hdr",
            { T("切り捨てる", "Cut off"), T("2 倍まで残す", "Keep up to 2x"), T("4 倍まで残す", "Keep up to 4x"), T("8 倍まで残す", "Keep up to 8x"), T("16 倍まで残す", "Keep up to 16x") })
        panel:ControlHelp(T("グレア・スミア・ボケが光の本当の強さで決まり、絞ると白飛びの中身が戻る。大きいほど暗い所の階調が粗くなる。HDR のマップで、ゲームの HDR が有効なときだけ効く。ナイトビジョンでは効かない。",
            "Glare, smear and blur follow the real strength of the light, and closing the iris brings back what was burnt out. Larger values make dark parts coarser. Needs an HDR map and HDR in the game's settings; night vision goes without."))
        panel:NumSlider(T("歪み (%)", "Distortion (%)"), "recam_distortion", 0, 300, 0)
        panel:NumSlider(T("周辺減光 (%)", "Dark corners (%)"), "recam_vignette", 0, 200, 0)
        panel:NumSlider(T("グレア (%)", "Glare (%)"), "recam_glare", 0, 300, 0)
        panel:NumSlider(T("グレアとフレアのニー (%)", "Knee of glare and flare (%)"), "recam_glare_knee", 0, 100, 0)
        panel:ControlHelp(T("白に近い明るさで、どれだけ緩やかに出始めるか。0 % は白だけに急に出る。大きいほど暗い所から少しずつ出て、100 % では画面全体が柔らかくにじむ。",
            "How gradually they set in towards white. At 0 % only white gives any. Larger values start in darker parts, little by little; 100 % makes the whole picture soft."))
        panel:NumSlider(T("レンズフレア (%)", "Lens flare (%)"), "recam_flare", 0, 300, 0)
        panel:NumSlider(T("レンズの汚れ (%)", "Dirt on the lens (%)"), "recam_dirt", 0, 300, 0)
        panel:ControlHelp(T("強い光が当たると光る。絞るか広角にすると、形がはっきりする。手振れ補正が入っていると、補正した分だけ画面の上を動く。",
            "It lights up in strong light. Closing the iris or zooming out makes it clearer. The image stabiliser moves it across the picture by what it corrects."))
        panel:NumSlider(T("スミア (縦の帯) (%)", "Smear, vertical (%)"), "recam_ccd_smear", 0, 300, 0)
        panel:NumSlider(T("スミアの閾値 (%)", "Smear threshold (%)"), "recam_ccd_smear_threshold", 0, 800, 0)
        panel:ControlHelp(T("100 % がゲームの白。それより上は、白を超える光だけに帯が出る (HDR のマップで recam_hdr が 1 以上のとき)。",
            "100 % is the white of the game. Above it, only brighter light gives streaks (on an HDR map with recam_hdr 1 or more)."))
        panel:NumSlider(T("スミアの長さ (%)", "Smear length (%)"), "recam_ccd_smear_length", 1, 100, 0)
        panel:NumSlider(T("モーションブラー (%)", "Motion blur (%)"), "recam_motion_blur", 0, 400, 0)
        panel:ControlHelp(T("100 % は実機と同じ 1/60 秒のシャッター、200 % は 1/30 秒。",
            "100 % is a shutter of 1/60 s as on a real one, 200 % is 1/30 s."))
        panel:NumSlider(T("ピントによる画角の変化 (%)", "Focus breathing (%)"), "recam_breathing", 0, 300, 0)

        panel:Help(T("ライト", "Video light"))
        panel:CheckBox(T("ライト", "Video light"), "recam_light")
        panel:NumSlider(T("明るさ (%)", "Brightness (%)"), "recam_light_power", 0, 200, 0)

        panel:Help(T("ナイトビジョン", "Night vision"))
        panel:CheckBox(T("ナイトビジョン", "Night vision"), "recam_night")
        panel:NumSlider(T("赤外ライト (%)", "Infrared lamp (%)"), "recam_night_lamp", 0, 200, 0)
        panel:NumSlider(T("感度 (%)", "Sensitivity (%)"), "recam_night_gain", 10, 300, 0)
        panel:NumSlider(T("ノイズ (%)", "Noise (%)"), "recam_night_noise", 0, 200, 0)

        panel:Help(T("表示", "Display"))
        Combo(panel, T("表示するもの", "Show"), "recam_osd",
            { T("なし", "Nothing"), T("下で選んだもの", "What is ticked below"), T("日時だけ", "Date and time only"), T("自分で書いた内容", "My own text") })
        Combo(panel, T("表示の言語", "Language"), "recam_osd_language",
            { T("ゲームの言語に合わせる", "As the game's menu"), "English", "日本語" })
        panel:CheckBox(T("電池", "Battery"), "recam_osd_battery")
        panel:CheckBox(T("REC とカウンタ", "REC and the counter"), "recam_osd_counter")
        panel:CheckBox(T("テープの残り", "Tape left"), "recam_osd_tape")
        panel:CheckBox(T("手振れ補正", "Image stabiliser"), "recam_osd_steady")
        panel:CheckBox(T("ピントを探している印", "Autofocus is searching"), "recam_osd_af")
        panel:CheckBox(T("ナイトビジョン・ライト・絞り・スポット測光", "Night vision, light, iris, spot metering"), "recam_osd_modes")
        panel:CheckBox(T("絞りを変えたとき", "Changes of the iris"), "recam_osd_iris")
        panel:CheckBox(T("ズームの目盛り", "Zoom scale"), "recam_osd_zoom")
        panel:CheckBox(T("日時", "Date and time"), "recam_osd_date")
        panel:Button(T("表示を自分で書く…", "Write the display..."), "recam_osd_edit")
        panel:ControlHelp(T("文字・位置・色を自由に決められる。開くと「自分で書いた内容」に切り替わる。",
            "Set the text, places and colours yourself. This switches to \"My own text\"."))
        panel:NumSlider(T("テープの長さ (分)", "Tape length (min)"), "recam_tape", 5, 480, 0)
        panel:NumSlider(T("電池の持ち (分)", "Battery life (min)"), "recam_battery", 5, 480, 0)

        panel:Help(T("日付と時刻", "Date and time"))
        Combo(panel, T("時計", "Clock"), "recam_clock",
            { T("PC の時計", "Clock of the PC"), T("設定した日時から進む", "Runs from the date below"), T("設定した日時で止める", "Stands at the date below") })
        panel:NumSlider(T("年", "Year"), "recam_year", 1980, 2099, 0)
        panel:NumSlider(T("月", "Month"), "recam_month", 1, 12, 0)
        panel:NumSlider(T("日", "Day"), "recam_day", 1, 31, 0)
        panel:NumSlider(T("時", "Hour"), "recam_hour", 0, 23, 0)
        panel:NumSlider(T("分", "Minute"), "recam_minute", 0, 59, 0)
        panel:Button(T("今の日時を入れる", "Use the current date and time"), "recam_now")
        Combo(panel, T("画面に出すもの", "Stamp"), "recam_stamp",
            { T("時刻と日付", "Time and date"), T("日付だけ", "Date only"), T("時刻だけ", "Time only") })
        Combo(panel, T("日付の書き方", "Date format"), "recam_date_format", { "OCT. 31 1998 / 1998年10月31日", "1998.10.31", "31.10.1998", T("1998.10.31 21:34 (1 行)", "1998.10.31 21:34 (one line)"),
            T("1998.10.31 21:34 (2 行)", "1998.10.31 21:34 (two lines)") })
        panel:CheckBox(T("24 時間表示", "24-hour clock"), "recam_24h")
        panel:CheckBox(T("秒も出す", "Show seconds"), "recam_seconds")

        panel:Help(T("マイク", "Microphone"))
        panel:CheckBox(T("カムコーダーのマイクで聞く", "Hear through the camcorder's microphone"), "recam_mic")
        panel:NumSlider(T("風切り音 (%)", "Wind (%)"), "recam_mic_wind", 0, 200, 0)
        panel:NumSlider(T("音割れ (%)", "Clipping (%)"), "recam_mic_clip", 0, 200, 0)
        panel:NumSlider(T("操作音・モーター (%)", "Handling and motor (%)"), "recam_mic_handling", 0, 200, 0)
        panel:NumSlider(T("ヒス (%)", "Hiss (%)"), "recam_mic_hiss", 0, 200, 0)
        panel:CheckBox(T("音もテープに記録する", "Record the sound on the tape"), "recam_mic_tape")
    end)
end)
