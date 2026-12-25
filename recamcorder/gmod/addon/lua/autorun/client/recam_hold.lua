-- How the camcorder is held, as the others (and the third person) see it.
--
-- The camcorder is placed in front of the eyes of the player, so that its
-- screen can be seen, and the arms are bent until the hands are on it: the
-- right one under the strap, the left one below the body. The hands are found
-- from the positions of the finger bones, so any player model with the usual
-- skeleton works.

RECAM = RECAM or {}
RECAM.Hold = {}

-- Points on the camcorder are in centimetres of model/camcorder.glb: left, up,
-- forward. The numbers are those of build-model.py.
local SCALE, ORIGIN = 1.35 / 2.54, Vector(0.2, 1.7, 0)

local function Point(left, up, forward)
    return Vector(forward - ORIGIN.z, left - ORIGIN.x, up - ORIGIN.y) * SCALE
end
local function Way(left, up, forward)
    return Vector(forward, left, up):GetNormalized()
end

-- Place of the camcorder from the eyes, in units: forward, left, up.
local PLACE = Vector(11, -3.4, -2)
-- Middle between the eyes, from the head bone.
local EYES = Vector(3.2, 0, 3.4)

-- `wrist`, the ways that the fingers and the thumb side of the palm point, the
-- way the elbow goes (forward, left, up of the player), and the ways of the
-- three bones of each finger from the thumb on.
local HANDS = {
    R = {
        wrist = Point(-4.1, 0.2, -8.2), fingers = Way(0.02, 0.3, 1), thumbs = Way(0, 1, -0.3),
        elbow = Vector(-0.25, -0.55, -1),
        curl = {
            [0] = { Way(0.25, 0.75, 0.6), Way(0.8, 0.12, 0.5), Way(0.95, -0.25, 0.3) },
            { Way(0.25, 0.4, 1), Way(0.95, 0.1, 0.6), Way(0.9, -0.35, 0.2) },
            { Way(0.15, 0.4, 1), Way(0.85, 0.3, 0.6), Way(0.95, -0.2, 0.2) },
            { Way(0.05, 0.35, 1), Way(0.6, 0.6, 0.7), Way(0.95, 0.1, 0.3) },
            { Way(0.03, 0.35, 1), Way(0.2, 0.6, 0.8), Way(0.5, 0.7, 0.5) },
        },
    },
    L = {
        wrist = Point(6.2, -3.6, -3.6), fingers = Way(-1, 0.05, 0.45), thumbs = Way(0.45, 0, 1),
        elbow = Vector(-0.25, 0.45, -1),
        curl = {
            [0] = { Way(-0.1, 0.1, 1), Way(-0.4, 0.2, 1), Way(-0.6, 0.2, 0.8) },
            { Way(-1, 0.05, 0.35), Way(-0.9, 0.5, 0.2), Way(-0.4, 1, 0.1) },
            { Way(-1, 0.05, 0.25), Way(-0.9, 0.5, 0.15), Way(-0.4, 1, 0.1) },
            { Way(-1, 0.05, 0.15), Way(-0.9, 0.5, 0.1), Way(-0.4, 1, 0.05) },
            { Way(-1, 0.05, 0.05), Way(-0.9, 0.5, 0), Way(-0.4, 1, 0) },
        },
    },
}

--
-- Bones
--

local PREFIX = "ValveBiped.Bip01_"

-- The bones of one arm and what hangs on them. `parts` names, for every bone
-- from the upper arm on, the last of upper arm, forearm and hand above it.
local function FindArm(ply, side)
    local arm = { fingers = {} }
    for key, name in pairs({ upper = "UpperArm", fore = "Forearm", hand = "Hand" }) do
        arm[key] = ply:LookupBone(PREFIX .. side .. "_" .. name)
        if not arm[key] then return end
    end
    for finger = 0, 4 do
        local base = PREFIX .. side .. "_Finger" .. finger
        arm.fingers[finger] = { ply:LookupBone(base), ply:LookupBone(base .. "1"), ply:LookupBone(base .. "2") }
    end
    -- Some hands have fewer fingers.
    arm.last = arm.fingers[4][1] or arm.fingers[3][1] or arm.fingers[2][1]
    if not (arm.fingers[1][1] and arm.last) then return end
    arm.middle = arm.last == arm.fingers[2][1] and arm.fingers[1][1] or arm.fingers[2][1]

    arm.parts, arm.order = { [arm.upper] = "upper", [arm.fore] = "fore", [arm.hand] = "hand" }, {}
    -- A parent always comes before its children.
    for bone = 0, ply:GetBoneCount() - 1 do
        arm.parts[bone] = arm.parts[bone] or arm.parts[ply:GetBoneParent(bone)]
        if arm.parts[bone] then arm.order[#arm.order + 1] = bone end
    end
    return arm
end

local skeletons = {}

local function Skeleton(ply)
    local model = ply:GetModel() or ""
    local found = skeletons[model]
    if found == nil then
        local head, right, left = ply:LookupBone(PREFIX .. "Head1"), FindArm(ply, "R"), FindArm(ply, "L")
        found = head and right and left and { head = head, R = right, L = left } or false
        skeletons[model] = found
    end
    return found
end

--
-- Turning
--

-- Moves what is at `from` with the axes `x`, `up` to `to` with the others.
local function Move(from, x, up, to, newX, newUp)
    local a, b = Matrix(), Matrix()
    a:SetTranslation(from) a:SetAngles(x:AngleEx(up))
    b:SetTranslation(to) b:SetAngles(newX:AngleEx(newUp))
    return b * a:GetInverseTR()
end

-- The shortest turn from one way to another, about `from`.
local function Swing(from, way, new)
    local axis = way:Cross(new)
    if axis:LengthSqr() < 1e-8 then return end
    return Move(from, way, axis, from, new, axis)
end

local function Flat(v, axis)
    v = v - axis * v:Dot(axis)
    v:Normalize()
    return v
end

local function PoseArm(ply, arm, hand, place, angles, facing)
    local bones = {}
    for _, bone in ipairs(arm.order) do bones[bone] = ply:GetBoneMatrix(bone) end
    if not (bones[arm.upper] and bones[arm.fore] and bones[arm.hand]) then return end

    local function At(bone) return bones[bone] and bones[bone]:GetTranslation() end
    local function Apply(turn, from)
        if not turn then return end
        for _, bone in ipairs(arm.order) do
            local part = arm.parts[bone]
            if bones[bone] and (part == "hand" or from == "upper" or part == from) then bones[bone] = turn * bones[bone] end
        end
    end
    local function World(way) local v = Vector(way) v:Rotate(angles) return v end

    local shoulder, elbow, wrist = At(arm.upper), At(arm.fore), At(arm.hand)
    local upper, fore = shoulder:Distance(elbow), elbow:Distance(wrist)
    local goal = LocalToWorld(hand.wrist, angle_zero, place, angles)
    local reach = goal - shoulder
    local distance = math.Clamp(reach:Length(), math.abs(upper - fore) + 0.5, upper + fore - 0.2)
    reach:Normalize()
    goal = shoulder + reach * distance

    -- The elbow, from the three lengths.
    local pole = Vector(hand.elbow) pole:Rotate(facing)
    pole = Flat(pole, reach)
    local along = (upper * upper - fore * fore + distance * distance) / (2 * distance)
    local bend = shoulder + reach * along + pole * math.sqrt(math.max(upper * upper - along * along, 0))

    local way, newWay = (elbow - shoulder):GetNormalized(), (bend - shoulder):GetNormalized()
    local hinge, newHinge = way:Cross(wrist - elbow), newWay:Cross(goal - bend)
    if hinge:LengthSqr() > 0.5 and newHinge:LengthSqr() > 0.5 then
        Apply(Move(shoulder, way, hinge, shoulder, newWay, newHinge), "upper")
    else
        Apply(Swing(shoulder, way, newWay), "upper")
    end
    local axis = (goal - bend):GetNormalized()
    Apply(Swing(bend, (At(arm.hand) - bend):GetNormalized(), axis), "fore")

    -- The palm: along the middle finger, and across from the little finger to the first.
    local first, middle, last = At(arm.fingers[1][1]), At(arm.middle), At(arm.last)
    if first and middle and last then
        local at = At(arm.hand)
        local x = (middle - at):GetNormalized()
        local across = Flat(first - last, x)
        local newX = World(hand.fingers)
        local newAcross = Flat(World(hand.thumbs), newX)

        -- Half of the turn of the hand is in the forearm.
        local a, b = Flat(across, axis), Flat(newAcross, axis)
        local twist = math.deg(math.atan2(a:Cross(b):Dot(axis), a:Dot(b))) / 2
        local turned = Vector(a)
        local spin = Angle() spin:RotateAroundAxis(axis, twist) turned:Rotate(spin)
        local turn = Move(bend, axis, a, bend, axis, turned)
        for _, bone in ipairs(arm.order) do
            if arm.parts[bone] == "fore" and bones[bone] then bones[bone] = turn * bones[bone] end
        end

        Apply(Move(at, x, x:Cross(across), goal, newX, newX:Cross(newAcross)), "hand")
    end

    for finger = 0, 4 do
        local chain = arm.fingers[finger]
        for joint = 1, 3 do
            local bone = chain[joint]
            if not bone or not bones[bone] then break end
            local at = At(bone)
            local next = chain[joint + 1] and At(chain[joint + 1])
            local now = next and (next - at):GetNormalized() or bones[bone]:GetForward()
            local turn = Swing(at, now, World(hand.curl[finger][joint]))
            if turn then
                for i = joint, 3 do
                    if chain[i] and bones[chain[i]] then bones[chain[i]] = turn * bones[chain[i]] end
                end
            end
        end
    end

    for bone, matrix in pairs(bones) do ply:SetBoneMatrix(bone, matrix) end
end

local function Holds(ply)
    local weapon = ply:GetActiveWeapon()
    return IsValid(weapon) and weapon:GetClass() == "weapon_recamcorder" and not ply:InVehicle()
end

local function Pose(ply)
    ply.RecamPlace = nil
    if not Holds(ply) then return end
    local skeleton = Skeleton(ply)
    local head = skeleton and ply:GetBoneMatrix(skeleton.head)
    if not head then return end

    local angles = ply:EyeAngles()
    angles.r = 0
    local eyes = LocalToWorld(EYES, angle_zero, head:GetTranslation(), angles)
    local place = LocalToWorld(PLACE, angle_zero, eyes, angles)
    local facing = Angle(0, angles.y, 0)
    for _, side in ipairs({ "R", "L" }) do PoseArm(ply, skeleton[side], HANDS[side], place, angles, facing) end
    ply.RecamPlace = { place = place, angles = angles }
end

-- Poses the player from now on, whenever the camcorder is in the hands.
local function Watch(ply)
    if ply.RecamHold or not Holds(ply) then return end
    ply.RecamHold = ply:AddCallback("BuildBonePositions", Pose)
    ply:InvalidateBoneCache()
end
hook.Add("PrePlayerDraw", "Recam_Hold", Watch)

-- Place and angles of the camcorder in the hands of the player, if any.
function RECAM.Hold.Camcorder(ply)
    Watch(ply)
    ply:SetupBones()
    local held = ply.RecamPlace
    if held then return held.place, held.angles end
end
