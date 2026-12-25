-- The "All parameters" window: every parameter of the RARVS engine.
--
-- The values come from the sliders under VHS tape and from an override file,
-- data/recamcorder/<recam_params>.json. The window edits that file. The list of the
-- parameters (data_static/recamcorder/params.json) is generated from the RARVS app,
-- see recamcorder/gmod/generate-params.mjs.

RECAM = RECAM or {}

-- Texts exist in Japanese and, where it differs, English.
local function Pick(texts)
    if not texts then return "" end
    local cv = GetConVar("gmod_language")
    return cv and cv:GetString() == "ja" and texts[1] or texts[2] or texts[1]
end

function RECAM.T(ja, en) return Pick({ ja, en }) end
local T = RECAM.T

local groups

local function LoadGroups()
    if groups then return groups end
    local text = file.Read("data_static/recamcorder/params.json", "GAME")
    groups = text and util.JSONToTable(text) or {}
    for _, group in ipairs(groups) do
        for _, control in ipairs(group.c) do control.group = group end
    end
    return groups
end

--
-- The override file
--

local FOLDER = "recamcorder"
local state = { values = {}, own = {}, text = "" }

local function FileName()
    return GetConVar("recam_params"):GetString()
end

-- Name of the file an edit still has to be written to.
local pending

local function Flush()
    if not pending then return end
    file.CreateDir(FOLDER)
    file.Write(FOLDER .. "/" .. pending .. ".json", state.text)
    pending = nil
end

local function Refresh()
    Flush()
    state.text = RECAM.ParamsText()
    local values, own = recamcorder.GetParams(RECAM.Knobs(), state.text)
    if not values then
        state.error = own
        return false
    end
    state.error = nil
    state.values, state.own = util.JSONToTable(values) or {}, util.JSONToTable(own) or {}
    return true
end

local function Write()
    Flush()
    RECAM.ApplyParams()
end

-- The file made for the first change; recam_params names it a frame later.
local created, createdAt = nil, 0

-- A name that is not taken, for the first change without a file.
local function NewName()
    local name, n = "custom", 1
    while file.Exists(FOLDER .. "/" .. name .. ".json", "DATA") do
        n = n + 1
        name = "custom" .. n
    end
    return name
end

-- `value` is a Lua value, or nil to return to the value of the sliders.
local function Edit(control, value)
    if control.cv then
        for i, option in ipairs(control.o) do
            if option.v == value then RunConsoleCommand(control.cv, tostring(i - 1)) end
        end
        state.values[control.p] = value
        return
    end
    local json
    if value ~= nil then
        if control.k == "json" then
            json = value
        elseif isstring(value) then
            -- TableToJSON does the quoting: {"v":"..."}
            json = string.match(util.TableToJSON({ v = value }), '^{%s*"v"%s*:%s*(.+)}$')
        else
            json = isnumber(value) and string.format("%.6f", value) or tostring(value)
        end
    end
    local text, err = recamcorder.EditParams(state.text, control.p, json)
    if not text then
        state.error = err
        return
    end
    -- A free text can be wrong; keep the last file that works.
    local ok, message = recamcorder.GetParams(RECAM.Knobs(), text)
    if not ok then
        state.error = message
        return
    end
    state.error = nil
    state.text = text
    if value == nil then
        state.own[control.p] = nil
        state.values = util.JSONToTable(ok) or state.values
    else
        state.own[control.p] = value
        state.values[control.p] = value
    end
    pending = pending or FileName()
    if pending == "" and created and RealTime() - createdAt < 0.5 then pending = created end
    if pending == "" then
        -- The file must exist when the change of the name is noticed.
        created, createdAt = NewName(), RealTime()
        pending = created
        Flush()
        RunConsoleCommand("recam_params", created)
        return
    end
    -- A slider sends many values a second.
    timer.Create("Recam_WriteParams", 0.12, 1, Write)
end

--
-- Window
--

local CHANGED = Color(255, 200, 90)
local FAINT = Color(170, 170, 170)
local INACTIVE = 70

local function Decimals(step)
    if step >= 1 then return 0 end
    return math.Clamp(math.ceil(-math.log10(step) - 1e-6), 1, 4)
end

local Row = {}

function Row:Init()
    self:SetTall(28)
    self:Dock(TOP)
    self:DockMargin(0, 0, 8, 2)

    self.reset = self:Add("DButton")
    self.reset:Dock(RIGHT)
    self.reset:SetWide(24)
    self.reset:DockMargin(6, 2, 0, 2)
    self.reset:SetText("")
    self.reset:SetIcon("icon16/arrow_undo.png")
    self.reset:SetTooltip(T("元に戻す", "Reset"))
    self.reset.DoClick = function()
        Edit(self.control, nil)
        self:ShowValue()
    end

    self.label = self:Add("DLabel")
    self.label:Dock(LEFT)
    self.label:SetWide(290)
end

function Row:Paint(w, h)
    if self:IsHovered() or self:IsChildHovered() then
        surface.SetDrawColor(255, 255, 255, 12)
        surface.DrawRect(0, 0, w, h)
    end
end

function Row:Changed()
    return not self.control.cv and state.own[self.control.p] ~= nil
end

function Row:Think()
    local changed = self:Changed()
    if changed == self.wasChanged then return end
    self.wasChanged = changed
    self.reset:SetVisible(changed)
    self.label:SetTextColor(changed and CHANGED or color_white)
end

-- Grey, but still editable, while the other settings leave it without effect.
function Row:UpdateActive()
    local active = RECAM.IsActive(state.values, self.control.p, RECAM.ShowsDisplay(),
        GetConVar("recam_mic"):GetBool() and GetConVar("recam_mic_tape"):GetBool())
    if active == self.active then return end
    self.active = active
    self:SetAlpha(active and 255 or INACTIVE)
end

-- Show the current value without writing it back.
function Row:ShowValue()
    self.loading = true
    self:Display(state.values[self.control.p])
    self.loading = false
end

function Row:Send(value)
    if not self.loading then Edit(self.control, value) end
end

function Row:SetControl(control, window)
    self.control, self.window = control, window
    local unit = control.u and " [" .. Pick(control.u) .. "]" or ""
    self.label:SetText(Pick(control.l) .. unit)

    if control.k == "range" then
        local slider = self:Add("DNumSlider")
        slider:Dock(FILL)
        slider.Label:SetVisible(false)
        slider:SetMinMax(control.min, control.max)
        slider:SetDecimals(Decimals(control.step))
        slider.OnValueChanged = function(_, value)
            value = math.Round(math.Round(value / control.step) * control.step, 4)
            if value ~= self.sent then
                self.sent = value
                self:Send(value)
            end
        end
        self.Display = function(_, value)
            self.sent = nil
            slider:SetValue(tonumber(value) or 0)
        end
    elseif control.k == "bool" then
        local box = self:Add("DCheckBox")
        box:SetSize(18, 18)
        box.OnChange = function(_, value) self:Send(value) end
        self.PerformLayout = function() box:SetPos(self.label:GetWide() + 8, 5) end
        self.Display = function(_, value) box:SetChecked(value == true) end
    elseif control.k == "select" then
        local box = self:Add("DComboBox")
        box:Dock(FILL)
        box:DockMargin(0, 2, 0, 2)
        box:SetSortItems(false)
        for _, option in ipairs(control.o) do box:AddChoice(Pick(option.l), option.v) end
        box.OnSelect = function(_, _, _, value) self:Send(value) end
        self.Display = function(_, value)
            for i, option in ipairs(control.o) do
                if option.v == value then box:ChooseOptionID(i) end
            end
        end
    else
        local entry = self:Add("DTextEntry")
        entry:Dock(FILL)
        entry:DockMargin(0, 2, 0, 2)
        if control.k ~= "text" then
            self:SetTall(110)
            entry:SetMultiline(true)
        end
        entry:SetUpdateOnType(true)
        entry.OnValueChange = function(_, value)
            if self.loading then return end
            -- The row may be gone when the timer fires.
            timer.Create("Recam_TypeParam" .. control.p, 0.4, 1, function() Edit(control, value) end)
        end
        self.Display = function(_, value) entry:SetText(tostring(value or "")) end
    end
    self:ShowValue()
    self:UpdateActive()
end

vgui.Register("RecamParamRow", Row, "DPanel")

local window

local function Matches(control, words)
    local text = string.lower(control.p .. " " .. table.concat(control.l, " ") .. " " .. table.concat(control.group.t, " "))
    for _, word in ipairs(words) do
        if not string.find(text, word, 1, true) then return false end
    end
    return true
end

function RECAM.OpenParams()
    if IsValid(window) then window:Remove() end
    if not RECAM.LoadModule() then return end
    LoadGroups()
    Refresh()

    window = vgui.Create("DFrame")
    window:SetTitle(T("テープの全パラメータ (RARVS)", "All parameters of the tape (RARVS)"))
    window:SetSize(math.min(ScrW() - 40, 860), math.min(ScrH() - 40, 640))
    window:SetSizable(true)
    window:SetMinWidth(640)
    window:SetMinHeight(360)
    window:Center()
    window:MakePopup()

    local top = window:Add("DPanel")
    top:Dock(TOP)
    top:SetTall(26)
    top:DockMargin(0, 0, 0, 6)
    top.Paint = nil

    local search = top:Add("DTextEntry")
    search:Dock(LEFT)
    search:SetWide(200)
    search:SetPlaceholderText(T("検索 (名前、tape.fm_noise など)", "Search (name, tape.fm_noise, ...)"))
    search:SetUpdateOnType(true)

    local clear = top:Add("DButton")
    clear:Dock(RIGHT)
    clear:SetWide(120)
    clear:SetText(T("すべて元に戻す", "Reset everything"))

    local new = top:Add("DButton")
    new:Dock(RIGHT)
    new:SetWide(110)
    new:DockMargin(0, 0, 6, 0)
    new:SetText(T("名前を付けて保存", "Save as..."))

    local files = top:Add("DComboBox")
    files:Dock(RIGHT)
    files:SetWide(180)
    files:DockMargin(0, 0, 6, 0)

    local help = window:Add("DScrollPanel")
    help:Dock(BOTTOM)
    help:SetTall(92)
    help:DockMargin(0, 6, 0, 0)
    local helpText = help:Add("DLabel")
    helpText:Dock(TOP)
    helpText:DockMargin(4, 0, 4, 0)
    helpText:SetWrap(true)
    helpText:SetAutoStretchVertical(true)
    helpText:SetText("")

    local status = window:Add("DLabel")
    status:Dock(BOTTOM)
    status:SetTall(18)
    status:DockMargin(4, 4, 4, 0)

    local list = window:Add("DListView")
    list:Dock(LEFT)
    list:SetWide(230)
    list:DockMargin(0, 0, 8, 0)
    list:SetMultiSelect(false)
    list:SetHideHeaders(true)
    list:AddColumn("")

    local rows = window:Add("DScrollPanel")
    rows:Dock(FILL)

    local shown = {}
    local function Fill(controls)
        rows:Clear()
        shown = {}
        for _, control in ipairs(controls) do
            local row = rows:Add("RecamParamRow")
            row:SetControl(control, window)
            shown[#shown + 1] = row
        end
        rows:GetVBar():SetScroll(0)
    end

    -- Everything that the override file sets, first in the list.
    local function Changed()
        local out = {}
        for _, group in ipairs(groups) do
            for _, control in ipairs(group.c) do
                if state.own[control.p] ~= nil then out[#out + 1] = control end
            end
        end
        return out
    end

    local current
    local function ShowGroup(group)
        current = group
        Fill(group and group.c or Changed())
        helpText:SetText(group and Pick(group.n) or T("変更したパラメータだけを表示している。", "Only the parameters you have changed."))
    end

    local changedLine = list:AddLine(T("★ 変更したもの", "* Changed"))
    for _, group in ipairs(groups) do
        list:AddLine(Pick(group.t)).group = group
    end
    list.OnRowSelected = function(_, _, line)
        search:SetText("")
        ShowGroup(line.group)
    end

    search.OnValueChange = function(_, value)
        local words = string.Explode("%s+", string.lower(string.Trim(value)), true)
        if words[1] == "" then
            ShowGroup(current)
            return
        end
        local found = {}
        for _, group in ipairs(groups) do
            for _, control in ipairs(group.c) do
                -- More rows than this only make the window slow.
                if #found < 60 and Matches(control, words) then found[#found + 1] = control end
            end
        end
        Fill(found)
        helpText:SetText(#found == 0 and T("見つからない。", "Nothing found.") or "")
    end

    local function ListFiles()
        files:Clear()
        files:SetSortItems(false)
        files:AddChoice(T("(変更なし)", "(no changes)"), "", FileName() == "")
        local known = FileName() == ""
        for _, name in ipairs(file.Find(FOLDER .. "/*.json", "DATA")) do
            name = string.StripExtension(name)
            known = known or name == FileName()
            files:AddChoice(name, name, name == FileName())
        end
        if not known then files:AddChoice(FileName(), FileName(), true) end
    end

    local function Reload()
        Refresh()
        for _, row in ipairs(shown) do
            if IsValid(row) then row:ShowValue() end
        end
        ListFiles()
    end
    window.Reload = Reload

    files.OnSelect = function(_, _, _, name)
        Flush()
        if name ~= FileName() then RunConsoleCommand("recam_params", name) end
    end

    new.DoClick = function()
        Derma_StringRequest(T("名前を付けて保存", "Save as"), T("data/recamcorder に保存する名前", "Name in data/recamcorder"), "", function(name)
            name = string.gsub(string.lower(string.Trim(name)), "[^%w_%-]", "_")
            if name == "" then return end
            Flush()
            if state.text == "" then state.text = "{}" end
            pending = name
            Flush()
            RunConsoleCommand("recam_params", name)
        end)
    end

    clear.DoClick = function()
        if FileName() == "" then return end
        Derma_Query(T("このファイルの変更をすべて消す。", "Remove all changes in this file?"), FileName() .. ".json",
            T("消す", "Remove"), function()
                state.text, pending = "{}", FileName()
                Write()
                Reload()
            end, T("やめる", "Cancel"))
    end

    local hovered, nextStatus, nextActive = nil, 0, 0
    local think = window.Think
    window.Think = function(self)
        think(self)

        local panel = vgui.GetHoveredPanel()
        while IsValid(panel) and not panel.control do panel = panel:GetParent() end
        if IsValid(panel) and panel ~= hovered then
            hovered = panel
            local text = Pick(panel.control.h)
            helpText:SetText(panel.control.p .. (text ~= "" and "\n" .. text or ""))
            help:GetVBar():SetScroll(0)
        end

        if RealTime() >= nextActive then
            nextActive = RealTime() + 0.1
            for _, row in ipairs(shown) do
                if IsValid(row) then row:UpdateActive() end
            end
        end

        if RealTime() < nextStatus then return end
        nextStatus = RealTime() + 0.3
        if state.error then
            status:SetTextColor(Color(255, 110, 90))
            status:SetText(state.error)
            return
        end
        local stats = recamcorder.GetStats()
        if not stats.running then
            status:SetTextColor(FAINT)
            status:SetText(T("テープは止まっている (カムコーダーを持つか、テープを有効にする)", "The tape is off (hold the camcorder or switch the tape on)"))
            return
        end
        local limit = GetConVar("recam_tape_standard"):GetInt() == 1 and 20 or 16.7
        status:SetTextColor(stats.field_ms > limit and Color(255, 110, 90) or FAINT)
        status:SetText(string.format(T("1 フィールド %.1f ms (%.1f ms を超えると映像が遅れる)", "%.1f ms per field (above %.1f ms the picture falls behind)"),
            stats.field_ms, limit))
    end

    ListFiles()
    if next(state.own) then list:SelectItem(changedLine) else list:SelectItem(list:GetLine(2)) end
    return window
end

-- The file or a slider was changed somewhere else.
for _, name in ipairs({ "params", "tape_standard", "tape_format", "tape_wear", "tape_noise", "tape_shake", "tape_fade" }) do
    cvars.AddChangeCallback("recam_" .. name, function()
        timer.Create("Recam_ReloadParams", 0.15, 1, function()
            if IsValid(window) then window.Reload() end
        end)
    end, "Recam_Params")
end

concommand.Add("recam_all_params", function() RECAM.OpenParams() end, nil, "Edit all parameters of RARVS")
