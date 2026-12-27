-- The camcorder's display as the user writes it (recam_osd 3), and the window for
-- it. The texts are data/recamcorder/osd.txt and, for what is recorded on the tape,
-- osd_tape.txt; the words in braces are filled in by the module
-- (recamcorder/core/src/camera/display.rs).

RECAM = RECAM or {}
RECAM.Osd = {}

local T = function(...) return RECAM.T(...) end
local FILES = { text = "recamcorder/osd.txt", tape = "recamcorder/osd_tape.txt" }

-- JSON of a text.
local function Quote(text)
    return '"' .. string.gsub(text, '[%c"\\]', function(c) return string.format("\\u%04x", string.byte(c)) end) .. '"'
end

-- More fields for the JSON of the settings. Without a file the module takes its own text.
function RECAM.Osd.Fields(out)
    for name, key in pairs({ text = "osd_text", tape = "osd_tape_text" }) do
        local text = file.Read(FILES[name], "DATA")
        if text then out[#out + 1] = string.format('"%s":%s', key, Quote(text)) end
    end
end

-- The words, for the window. The markup itself is that of the RARVS OSD.
local WORDS = {
    { "{mode} {rec} {stby}", "REC / STBY、録画中だけ、待機中だけ", "REC / STBY, only while recording, only while not" },
    { "{counter} {tape_min}", "テープのカウンタ、残り (分)", "Tape counter, minutes left" },
    { "{battery} {battery_min} {battery_pct}", "電池のアイコン、残り (分)、残り (%)", "Battery icon, minutes left, percent left" },
    { "{min}", "残りの後に付ける単位 (分 / min)", "The unit after what is left (min)" },
    { "{steady} {af} {mf}", "手振れ補正、ピントを探す間だけ点滅、マニュアルフォーカスの間だけ", "Stabiliser, blinks while the focus searches, only with manual focus" },
    { "{night} {light} {iris} {spot}", "使っている間だけ出る", "Only while they are in use" },
    { "{iris_change} {focus_change} {zoom}", "変えた直後の 2 秒だけ出る", "For 2 seconds after a change" },
    { "{zoom_x} {focus}", "倍率、ピントの距離", "Magnification, distance in focus" },
    { "{stamp} {date} {time}", "設定した書き方の日時", "Date and time as set above" },
    { "{Y} {M} {MON} {D} {h} {h12} {ampm} {m} {s}", "日時を 1 つずつ", "Parts of the date and time" },
    { "<pos=56,40> <align=left|center|right>", "位置 (画面は 754×480)、揃え", "Place (the picture is 754x480), alignment" },
    { "<color=#ff4030> <edge=black> <bg=blue> <shadow=black>", "文字、縁、帯、影の色。</color> で終わる", "Colour of the text, edge, band, shadow; ends with </color>" },
    { "<size=2> <blink>", "大きさ 1〜8、点滅", "Size 1 to 8, blinking" },
    { "{icon:tape} \\{ \\<", "アイコン、記号そのもの", "Icon, the sign itself" },
}

local window

function RECAM.Osd.Open()
    if IsValid(window) then window:Remove() end
    if not RECAM.LoadModule() then return end
    local usual = {}
    usual.text, usual.tape = recamcorder.GetOsdText()
    -- What is edited is what should be seen.
    RunConsoleCommand("recam_osd", "3")

    window = vgui.Create("DFrame")
    window:SetTitle(T("カムコーダーの表示を書く", "Write the camcorder's display"))
    window:SetSize(math.min(760, ScrW() - 40), math.min(640, ScrH() - 40))
    window:SetSizable(true)
    window:Center()
    window:MakePopup()

    -- What is written, since the panels are gone when the window closes.
    local entries, texts = {}, {}
    local function Save()
        file.CreateDir("recamcorder")
        for name, text in pairs(texts) do file.Write(FILES[name], text) end
        RECAM.ApplyCamera()
    end
    window.OnRemove = function()
        if not timer.Exists("Recam_SaveOsd") then return end
        timer.Remove("Recam_SaveOsd")
        Save()
    end

    local function Label(text)
        local label = window:Add("DLabel")
        label:Dock(TOP)
        label:DockMargin(4, 6, 4, 2)
        label:SetText(text)
        return label
    end
    local function Entry(name, tall)
        local entry = window:Add("DTextEntry")
        entry:Dock(TOP)
        entry:SetTall(tall)
        entry:SetMultiline(true)
        entry:SetFont("DebugFixed")
        entry:SetUpdateOnType(true)
        texts[name] = file.Read(FILES[name], "DATA") or usual[name]
        entry:SetText(texts[name])
        entry.OnValueChange = function(_, value)
            texts[name] = value
            timer.Create("Recam_SaveOsd", 0.3, 1, Save)
        end
        entries[name] = entry
    end
    Label(T("テープの後に重ねる表示 (劣化しない)", "Shown on top of the tape (stays clean)"))
    Entry("text", 230)
    Label(T("テープに録画される表示 (画面の左下)", "Recorded on the tape (lower left)"))
    Entry("tape", 56)

    local reset = window:Add("DButton")
    reset:Dock(TOP)
    reset:DockMargin(0, 6, 0, 0)
    reset:SetText(T("標準の内容に戻す", "Back to the usual display"))
    reset.DoClick = function()
        Derma_Query(T("書いた内容を消して、標準の内容に戻す。", "Replace what you wrote with the usual display?"), window:GetTitle(),
            T("戻す", "Replace"), function()
                if not IsValid(window) then return end
                for name, entry in pairs(entries) do
                    texts[name] = usual[name]
                    entry:SetText(usual[name])
                end
                Save()
            end, T("やめる", "Cancel"))
    end

    Label(T("使える言葉。中身が空の言葉だけの行は詰められる。", "Words to use. A line whose words are all empty takes no room."))
    local list = window:Add("DListView")
    list:Dock(FILL)
    list:SetMultiSelect(false)
    list:AddColumn(T("書き方", "Write")):SetFixedWidth(330)
    list:AddColumn(T("出るもの", "Shows"))
    for _, w in ipairs(WORDS) do list:AddLine(w[1], T(w[2], w[3])) end
    return window
end

concommand.Add("recam_osd_edit", function() RECAM.Osd.Open() end, nil, "Camcorder: write what its display shows")
