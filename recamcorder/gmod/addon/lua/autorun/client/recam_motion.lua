-- The motion blur of the camcorder: what moves while its shutter is open is spread
-- along its way. The module tells for how long that is; here it is found out how
-- the camera and the things around it moved in that time. The shaders are
-- recam_motion*.hlsl in recamcorder/gmod/shaders.

RECAM = RECAM or {}
RECAM.Motion = {}

local FAR = 4000 -- units; the depth buffer ends here
-- Longest way in screen widths, and the longest time to remember [s].
local LONGEST, REMEMBER = 0.2, 0.3
-- Most things with a way of their own (MOST in recam_motion.hlsl), and how far
-- away and how often they are looked for [units, s].
local MOST, AROUND, LOOK = 8, 3000, 0.2
-- A jump of the camera or of a thing within one frame that is no movement [units].
local JUMP = 400
local TILES_W, TILES_H = 40, 24

local function Mix(part, a, b) return a + (b - a) * part end

-- Poses with the time `at`, the newest last.
local function Remember(poses, new)
    local last = poses[#poses]
    -- The game stands still.
    if last and new.at <= last.at then
        if new.at == last.at then return end
        table.Empty(poses)
    elseif last and (last.pos - new.pos):Length() > JUMP then
        table.Empty(poses)
    end
    poses[#poses + 1] = new
    while poses[2] and poses[2].at < new.at - REMEMBER do table.remove(poses, 1) end
end

-- The pose at a time, between the two that are known.
local function At(poses, at)
    for i = #poses - 1, 1, -1 do
        local a, b = poses[i], poses[i + 1]
        if a.at <= at then
            local part = math.Clamp((at - a.at) / (b.at - a.at), 0, 1)
            return {
                pos = Mix(part, a.pos, b.pos),
                x = Mix(part, a.x, b.x):GetNormalized(), y = Mix(part, a.y, b.y):GetNormalized(), z = Mix(part, a.z, b.z):GetNormalized(),
                right = a.right and Mix(part, a.right, b.right), up = a.up and Mix(part, a.up, b.up),
            }
        end
    end
    return poses[1]
end

local camera, things = {}, {}
local nextLook = 0

function RECAM.Motion.Reset()
    camera, things, nextLook = {}, {}, 0
end

--
-- Things that move by themselves
--

local X, Y, Z = Vector(1, 0, 0), Vector(0, 1, 0), Vector(0, 0, 1)

-- Limbs reach out of the box of a body, and its rotation is not that of the limbs.
local function IsBody(ent) return ent:IsPlayer() or ent:IsNPC() or ent:IsNextBot() or ent:IsRagdoll() end

local function Look(ply, eye)
    local found = {}
    for _, ent in ipairs(ents.FindInSphere(eye, AROUND)) do
        if ent ~= ply and not ent:IsWorld() and not ent:IsWeapon() and not ent:GetNoDraw() and not ent:IsDormant()
            and not IsValid(ent:GetParent()) and ent:GetModelRadius() then
            found[ent] = things[ent] or { poses = {} }
        end
    end
    -- What one sits in is all around the camera.
    local vehicle = ply:GetVehicle()
    if IsValid(vehicle) then
        local root = vehicle
        while IsValid(root:GetParent()) do root = root:GetParent() end
        found[root] = things[root] or { poses = {} }
    end
    things = found
end

-- Where it is, and half the size of its box.
local function Pose(ent, at)
    local low, high
    if IsBody(ent) then
        low, high = ent:WorldSpaceAABB()
        low, high = low + Vector(-8, -8, 2), high + Vector(8, 8, 4)
        return { at = at, pos = (low + high) * 0.5, x = X, y = Y, z = Z }, (high - low) * 0.5
    end
    low, high = ent:OBBMins(), ent:OBBMaxs()
    local angles, middle = ent:GetAngles(), (low + high) * 0.5
    local x, y, z = angles:Forward(), angles:Right() * -1, angles:Up()
    return { at = at, pos = ent:GetPos() + x * middle.x + y * middle.y + z * middle.z, x = x, y = y, z = z },
        (high - low) * 0.5 + Vector(1, 1, 1)
end

-- Called once per frame with the view of the camcorder.
function RECAM.Motion.Update(ply, origin, angles, state)
    if state.shutter <= 0 then
        if camera[1] then RECAM.Motion.Reset() end
        return
    end
    local at = CurTime()
    -- `fov` is that of the 4:3 picture.
    local up = math.tan(math.rad(state.fov) / 2) * 3 / 4
    Remember(camera, { at = at, pos = origin, x = angles:Forward(), y = angles:Right(), z = angles:Up(),
        right = up * ScrW() / ScrH(), up = up })
    if RealTime() >= nextLook or nextLook - RealTime() > 1 then
        nextLook = RealTime() + LOOK
        Look(ply, origin)
    end
    for ent, thing in pairs(things) do
        if IsValid(ent) then
            local pose
            pose, thing.half = Pose(ent, at)
            Remember(thing.poses, pose)
        else
            things[ent] = nil
        end
    end
end

--
-- Numbers for the shaders
--

-- Three rows of four: where a point was when the shutter opened, less where it is,
-- as the camera sees it. `x`, `y` and `z` are the directions of the camera now as
-- they were turned then, and `from` the way from the camera then to that now.
local function Way(now, before, x, y, z, from)
    y, z, from = y * now.right, z * now.up, from * (1 / FAR)
    local f, r, u = before.x, before.y * (1 / before.right), before.z * (1 / before.up)
    return {
        { x:Dot(f) - 1, y:Dot(f), z:Dot(f), from:Dot(f) },
        { x:Dot(r), y:Dot(r) - 1, z:Dot(r), from:Dot(r) },
        { x:Dot(u), y:Dot(u), z:Dot(u) - 1, from:Dot(u) },
    }
end

-- The same for a thing, and its box: a point is in it if none of the three rows is
-- larger than 1 / depth.
local function Thing(now, before, thing, opened)
    local new, old = thing.poses[#thing.poses], At(thing.poses, opened)
    local function Turn(v) return old.x * new.x:Dot(v) + old.y * new.y:Dot(v) + old.z * new.z:Dot(v) end
    local rows = Way(now, before, Turn(now.x), Turn(now.y), Turn(now.z), Turn(now.pos - new.pos) + old.pos - before.pos)
    local box, away = {}, now.pos - new.pos
    for i, axis in ipairs({ "x", "y", "z" }) do
        local direction = new[axis] * (FAR / math.max(thing.half[axis], 1))
        box[i] = { direction:Dot(now.x), direction:Dot(now.y) * now.right, direction:Dot(now.z) * now.up, direction:Dot(away) / FAR }
    end
    return rows, box
end

-- The things with the longest ways; smaller ones first, since they may be in a larger one.
local function Movers(now, opened)
    local list = {}
    for ent, thing in pairs(things) do
        local new = thing.poses[#thing.poses]
        if new and new.at == now.at and thing.poses[2] then
            local old = At(thing.poses, opened)
            local size = thing.half:Length()
            local turned = math.max((new.x - old.x):Length(), (new.y - old.y):Length(), (new.z - old.z):Length())
            local moved = (new.pos - old.pos):Length() + turned * size
            -- Not if it is behind the camera.
            local away = new.pos - now.pos
            if moved > 0.05 and away:Dot(now.x) > -size then
                list[#list + 1] = { thing = thing, size = size, seen = moved / math.max(away:Length() - size, 10) }
            end
        end
    end
    table.sort(list, function(a, b) return a.seen > b.seen end)
    for i = #list, MOST + 1, -1 do list[i] = nil end
    table.sort(list, function(a, b) return a.size < b.size end)
    return list
end

--
-- Drawing
--

local function Load(name)
    local material
    return function()
        material = material or Material("recamcorder/" .. name)
        return not material:IsError() and material or nil
    end
end
local Data, Ways, Tile, Near, Blur = Load("motion_data"), Load("motion"), Load("motion_tile"), Load("motion_tile_near"), Load("motion_blur")
-- One material for each: the settings of one may only be read when the frame is drawn.
local Lights = { glow = Load("motion_glow"), flare = Load("motion_flare") }
-- The ways of this frame, for RECAM.Motion.Spread.
local current

-- Not rounded to 256 steps, and read without mixing pixels.
local function Target(name, width, height)
    return GetRenderTargetEx("recam_motion_" .. name .. "_" .. width .. "x" .. height, width, height, RT_SIZE_LITERAL,
        MATERIAL_RT_DEPTH_NONE, bit.bor(1, 4, 8, 256, 512), 0, IMAGE_FORMAT_RGBA16161616F)
end

local function Pass(target, width, height, material)
    render.PushRenderTarget(target, 0, 0, width, height)
        render.SetMaterial(material)
        render.DrawScreenQuad()
    render.PopRenderTarget()
end

local PARTS = { "x", "y", "z", "w" }

-- The columns of three rows, as the texels of row `index`.
local function Write(target, material, index, rows)
    for i = 1, 4 do
        for j = 1, 3 do material:SetFloat("$c" .. i - 1 .. "_" .. PARTS[j], rows[j][i]) end
    end
    material:SetFloat("$c0_w", index)
    Pass(target, 4, MOST * 2, material)
end

local function Active()
    local state = RECAM.State()
    return state and state.shutter > 0 and camera[2] and state or nil
end

local function Spread(material, source, all, longest, width, height, white)
    material:SetTexture("$basetexture", source)
    material:SetTexture("$texture1", all)
    material:SetTexture("$texture2", longest)
    material:SetFloat("$c0_x", 1 / width)
    material:SetFloat("$c0_y", 1 / height)
    material:SetFloat("$c0_z", ScrW() / ScrH())
    material:SetFloat("$c0_w", white)
end

-- Blurs what is on the screen. Called before the lens.
function RECAM.Motion.Draw()
    current = nil
    local state = Active()
    local data, ways, tile, near, blur = Data(), Ways(), Tile(), Near(), Blur()
    if not state or not (data and ways and tile and near and blur) then return end
    local w, h = ScrW(), ScrH()
    local now = camera[#camera]
    local opened = now.at - state.shutter
    local before = At(camera, opened)

    local list = Movers(now, opened)
    local objects = Target("data", 4, MOST * 2)
    for i, mover in ipairs(list) do
        local rows, box = Thing(now, before, mover.thing, opened)
        Write(objects, data, i * 2 - 2, rows)
        Write(objects, data, i * 2 - 1, box)
    end

    for i, row in ipairs(Way(now, before, now.x, now.y, now.z, now.pos - before.pos)) do
        for j = 1, 4 do ways:SetFloat("$c" .. i - 1 .. "_" .. PARTS[j], row[j]) end
    end
    ways:SetTexture("$basetexture", render.GetResolvedFullFrameDepth())
    ways:SetTexture("$texture1", objects)
    ways:SetFloat("$c3_x", #list)
    ways:SetFloat("$c3_y", LONGEST)
    ways:SetFloat("$c3_z", w / h)
    local all = Target("ways", w, h)
    Pass(all, w, h, ways)

    local tiles, longest = Target("tiles", TILES_W, TILES_H), Target("longest", TILES_W, TILES_H)
    tile:SetTexture("$basetexture", all)
    tile:SetFloat("$c0_x", 0)
    tile:SetFloat("$c0_y", w / h)
    Pass(tiles, TILES_W, TILES_H, tile)
    near:SetTexture("$basetexture", tiles)
    near:SetFloat("$c0_x", 1)
    near:SetFloat("$c0_y", w / h)
    Pass(longest, TILES_W, TILES_H, near)

    local tone = render.GetToneMappingScaleLinear()
    render.SetToneMappingScaleLinear(Vector(1, 1, 1))
    render.UpdateScreenEffectTexture()
    Spread(blur, render.GetScreenEffectTexture(), all, longest, w, h, RECAM.Focus.WhiteScale())
    render.SetMaterial(blur)
    render.DrawScreenQuad()
    render.SetToneMappingScaleLinear(tone)
    current = { all, longest }
end

-- The same for the small picture `source` of what is bright, for the "glow" or the
-- "flare". Its light is spread, but does not grow. Returns the picture to use.
function RECAM.Motion.Spread(name, source, width, height)
    local material = Lights[name]()
    if not current or not material then return source end
    local target = GetRenderTargetEx("recam_motion_" .. name .. "_v1", width, height, RT_SIZE_LITERAL,
        MATERIAL_RT_DEPTH_NONE, bit.bor(4, 8, 256, 512), 0, IMAGE_FORMAT_BGRA8888)
    Spread(material, source, current[1], current[2], width, height, -1)
    Pass(target, width, height, material)
    return target
end

hook.Add("NeedsDepthPass", "Recam_Motion", function()
    if Active() then return true end
end)

-- The blur of the game itself would come on top.
hook.Add("GetMotionBlurValues", "Recam_Motion", function()
    if Active() then return 0, 0, 0, 0 end
end)
