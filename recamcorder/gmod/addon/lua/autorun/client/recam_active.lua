-- Which parameters have an effect with the current settings.
--
-- The rules are those of the RARVS app, stored as decision trees in
-- data_static/recamcorder/active.json (see recamcorder/gmod/generate-params.mjs).

RECAM = RECAM or {}

local rules

local function Kind(node, value)
    if node.k == "bool" then return value == true and "on" or "off" end
    if node.k == "range" then
        value = tonumber(value) or 0
        return value > 0 and "more" or value < 0 and "less" or "zero"
    end
    if node.k == "text" then
        value = string.lower(string.match(tostring(value or ""), "^%s*(.-)%s*$"))
        if value == "" then return "empty" end
        return string.match(value, "%.[to]tc$") and "collection" or "text"
    end
    return "=" .. tostring(value)
end

-- What the app says about the tape and the receiver.
local function Rule(values, path)
    if not rules then
        local text = file.Read("data_static/recamcorder/active.json", "GAME")
        rules = text and util.JSONToTable(text) or { nodes = {}, paths = {} }
    end
    local at = rules.paths[path]
    if at == nil then return true end
    while isnumber(at) do
        local node = rules.nodes[at]
        local branch = node.b[Kind(node, values[node.p])]
        if branch == nil then branch = node.d end
        at = branch
    end
    return at
end

local function Starts(path, prefix) return string.sub(path, 1, #prefix) == prefix end

-- The disc players; the first one that is switched on plays (recamcorder/core/src/machine.rs).
local DISCS = { "ld", "ced", "dvd", "vcd" }

-- A disc player takes the place of everything up to the receiver.
local function DiscRule(values, path, disc)
    if path == "standard" or path == "seed" then return true end
    -- Its own switch, and those of the players that go before it.
    for _, name in ipairs(DISCS) do
        if path == name .. ".enabled" then return true end
        if name == disc then break end
    end
    if Starts(path, disc .. ".") or Starts(path, "audio.") then return Rule(values, path) end
    if not Starts(path, "decoder.") or disc == "vcd" then return false end
    -- The receiver sees the player as it would see a deck with this output.
    return Rule(setmetatable({
        ["encoder.enabled"] = true,
        ["rf.enabled"] = false,
        ["tape.enabled"] = true,
        ["tape.format"] = "vhs",
        ["output.connection"] = disc == "dvd" and values["dvd.output"] or "composite",
    }, { __index = values }), path)
end

-- `values` maps the paths to the values in effect. `display` is true while the
-- camcorder draws its own display, `sound` while the tape gets the sound.
function RECAM.IsActive(values, path, display, sound)
    if Starts(path, "audio.") and not sound then return false end
    for _, disc in ipairs(DISCS) do
        if values[disc .. ".enabled"] then return DiscRule(values, path, disc) end
    end
    if display and Starts(path, "osd.") then
        -- Its text replaces that of the parameters; the look stays theirs.
        if path == "osd.enabled" or path == "osd.mode" or path == "osd.markup" or path == "osd.elements"
            or path == "osd.graphics" or Starts(path, "osd.sim.") then
            return false
        end
        return Rule(setmetatable({ ["osd.enabled"] = true }, { __index = values }), path)
    end
    return Rule(values, path)
end
