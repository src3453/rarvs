-- The camcorder of reCamcorder.
--
-- While it is in the hands the player looks through its viewfinder: the view
-- moves like a camera held by a person (recam_camera.lua), is drawn through its
-- lens (recam_focus.lua, recam_night.lua) and goes through the tape (recam.lua),
-- all in autorun/client.
--
-- REC only runs the tape counter on the display; no file is written.

AddCSLuaFile()

SWEP.PrintName = "reCamcorder"
SWEP.Author = "reCamcorder"
SWEP.Category = "reCamcorder"
SWEP.Instructions = "Primary: REC / STBY\nSecondary: zoom in\nReload: zoom out\nUse + primary: video light\nUse + secondary: SteadyShot\nUse + reload: night vision\nUse + mouse wheel: manual focus"
SWEP.Spawnable = true
SWEP.IconOverride = "materials/entities/weapon_recamcorder.png"

SWEP.ViewModel = Model("models/weapons/c_arms_animations.mdl")
SWEP.WorldModel = Model("models/recamcorder/camcorder.mdl")
SWEP.UseHands = false

SWEP.Slot = 5
SWEP.SlotPos = 2
SWEP.DrawAmmo = false
SWEP.DrawCrosshair = false
SWEP.AutoSwitchTo = false
SWEP.AutoSwitchFrom = false

SWEP.Primary.ClipSize = -1
SWEP.Primary.DefaultClip = -1
SWEP.Primary.Automatic = false
SWEP.Primary.Ammo = "none"
SWEP.Secondary.ClipSize = -1
SWEP.Secondary.DefaultClip = -1
SWEP.Secondary.Automatic = true
SWEP.Secondary.Ammo = "none"

function SWEP:SetupDataTables()
    self:NetworkVar("Bool", 0, "Recording")
    self:NetworkVar("Float", 0, "RecordStart") -- CurTime() when REC was pressed
    self:NetworkVar("Float", 1, "TapeBefore") -- seconds recorded before that
end

function SWEP:Initialize()
    self:SetHoldType("camera")
end

function SWEP:TapeSeconds()
    local now = self:GetRecording() and CurTime() - self:GetRecordStart() or 0
    return self:GetTapeBefore() + math.max(now, 0)
end

function SWEP:SetTapeRunning(run)
    if run == self:GetRecording() then return end
    if run then
        self:SetRecordStart(CurTime())
    else
        self:SetTapeBefore(self:TapeSeconds())
    end
    self:SetRecording(run)
end

function SWEP:PrimaryAttack()
    self:SetNextPrimaryFire(CurTime() + 0.4)
    -- With USE it is the switch of the light, see Lever below.
    local owner = self:GetOwner()
    if IsValid(owner) and owner:IsPlayer() and owner:KeyDown(IN_USE) then return end
    self:SetTapeRunning(not self:GetRecording())
    self:EmitSound("buttons/lightswitch2.wav", 50, self:GetRecording() and 130 or 110, 0.4)
end

-- Zooming is read from the keys in the view code below.
function SWEP:SecondaryAttack() end
function SWEP:Reload() end

function SWEP:Deploy()
    return true
end

function SWEP:Holster()
    self:SetTapeRunning(false)
    return true
end

function SWEP:OnDrop()
    self:SetTapeRunning(false)
end

function SWEP:ShouldDropOnDie()
    return false
end

if SERVER then return end

-- With USE these keys are switches.
local SWITCHES = { [IN_ATTACK] = "light", [IN_ATTACK2] = "steady", [IN_RELOAD] = "night" }
local down = {}
-- Set while a zoom key is held that was pressed as a switch.
local switched = false

-- The zoom lever, -1 (wide) to 1 (long).
local function Lever(ply)
    local free = not vgui.CursorVisible()
    for key, name in pairs(SWITCHES) do
        local now = ply:KeyDown(key)
        if now and not down[key] and free and ply:KeyDown(IN_USE) then
            RunConsoleCommand("recam_" .. name .. "_toggle")
            if key ~= IN_ATTACK then switched = true end
        end
        down[key] = now
    end
    if not down[IN_ATTACK2] and not down[IN_RELOAD] then switched = false end
    if switched or not free then return 0 end
    return (down[IN_ATTACK2] and 1 or 0) - (down[IN_RELOAD] and 1 or 0)
end

local lastFrame, lastTime = -1, 0

function SWEP:CalcView(ply, origin, angles, fov)
    if ply ~= LocalPlayer() or ply:ShouldDrawLocalPlayer() then return origin, angles, fov end
    -- The view can be asked for several times per frame.
    local fresh = lastFrame ~= FrameNumber()
    local state
    if fresh then
        local now = CurTime()
        local dt = math.Clamp(now - lastTime, 0, 0.1)
        lastFrame, lastTime = FrameNumber(), now
        state = RECAM.Step(ply, angles, dt, Lever(ply), self:GetRecording(), self:TapeSeconds())
    else
        state = RECAM.State()
    end
    -- Without the module it is a plain view.
    if not state then return origin, angles, fov end
    local eye = origin - Vector(0, 0, state.down / RECAM.METRES)
    -- Source counts pitch down and yaw to the left.
    local view = angles + Angle(-state.pitch, -state.yaw, state.roll)
    if fresh then
        RECAM.Night.Update(eye, view, state)
        RECAM.Focus.Update(ply, eye, view, state)
        RECAM.Motion.Update(ply, eye, view, state)
    end
    return eye, view, state.fov
end

function SWEP:AdjustMouseSensitivity()
    local state = RECAM.State()
    if not state then return end
    return math.tan(math.rad(state.fov) / 2) / state.digital / math.tan(math.rad(75) / 2)
end

--
-- Everything else on the screen
--

-- In the hands of a player it is drawn where recam_hold.lua puts it.
local held

function SWEP:DrawWorldModel(flags)
    local owner = self:GetOwner()
    local carried = IsValid(owner)
    -- The shadow would be at the feet.
    if self.castsShadow == carried or self.castsShadow == nil then
        self.castsShadow = not carried
        self:DrawShadow(not carried)
    end
    if not carried then return self:DrawModel(flags) end

    local place, angles = RECAM.Hold.Camcorder(owner)
    if not place then return end
    if not IsValid(held) then
        held = ClientsideModel(self.WorldModel, RENDERGROUP_OPAQUE)
        if not IsValid(held) then return end
        held:SetNoDraw(true)
    end
    held:SetRenderOrigin(place)
    held:SetRenderAngles(angles)
    held:SetupBones()
    held:DrawModel(flags)
end

function SWEP:PreDrawViewModel()
    return true
end

function SWEP:HUDShouldDraw(name)
    return name == "CHudWeaponSelection" or name == "CHudChat" or name == "CHudGMod" or name == "NetGraph"
end

function SWEP:PrintWeaponInfo() end
