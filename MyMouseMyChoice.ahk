#Requires AutoHotkey v2.0
#Warn All, Off
#SingleInstance Force

; Prevent duplicate instances across compiled exe and script forms
try {
    myPid := DllCall("GetCurrentProcessId")
    if (A_IsCompiled) {
        for p in ComObjGet("winmgmts:").ExecQuery("Select ProcessId, CommandLine from Win32_Process where Name = 'AutoHotkey64.exe'") {
            if (p.ProcessId != myPid && InStr(p.CommandLine, "MyMouseMyChoice.ahk")) {
                try ProcessClose(p.ProcessId)
            }
        }
    } else {
        while (otherPid := ProcessExist("MyMouseMyChoice.exe")) {
            if (otherPid == myPid)
                break
            try ProcessClose(otherPid)
            Sleep(50)
        }
    }
}

; Ensure settings.ini exists
ConfigFile := A_ScriptDir . "\settings.ini"
if (!FileExist(ConfigFile) && FileExist(A_ScriptDir . "\settings.default.ini")) {
    try FileCopy(A_ScriptDir . "\settings.default.ini", ConfigFile)
}

; Check if Kernel Driver mode is enabled in settings
useInterception := (IniRead(ConfigFile, "General", "UseInterceptionDriver", "0") = "1")

; Only auto-elevate to Administrator when Kernel Driver mode is active!
if (useInterception && !A_IsAdmin) {
    try {
        argsStr := ""
        for arg in A_Args
            argsStr .= " " . arg
        if (A_IsCompiled)
            Run('*RunAs "' . A_ScriptFullPath . '" /restart' . argsStr)
        else
            Run('*RunAs "' . A_AhkPath . '" /restart "' . A_ScriptFullPath . '"' . argsStr)
        ExitApp()
    }
}
#MaxThreadsPerHotkey 10
#UseHook true
KeyHistory 0
SendMode("Input")
A_MenuMaskKey := "vkE8"
SetKeyDelay(-1, -1)
SetMouseDelay(-1)
SetDefaultMouseSpeed(0)
InstallKeybdHook()
; Note: InstallMouseHook is intentionally omitted so WH_MOUSE_LL is only dynamically
; engaged when custom mouse hotkeys are needed, eliminating idle wake-up cursor lag
Persistent(true)
; Elevate Windows system timer resolution to 1ms for ultra-responsive macro execution
DllCall("winmm\timeBeginPeriod", "uint", 1)
; Ensure input thread and driver hooks take precedence even during 100% CPU game loads
try ProcessSetPriority("High")

; --- Ultra-Low Latency & Anti-Idle Stutter Hardening ---
; 1. Exempt process from Windows 11 EcoQoS (Power Throttling)
; Prevents the OS from parking cores, throttling execution clocks, or degrading timer granularity on idle
try {
    hProcess := DllCall("kernel32\GetCurrentProcess", "ptr")
    powerThrottling := Buffer(12, 0)
    NumPut("uint", 1, powerThrottling, 0)          ; Version = PROCESS_POWER_THROTTLING_CURRENT_VERSION
    NumPut("uint", 0x1 | 0x2, powerThrottling, 4)  ; ControlMask = EXECUTION_SPEED | IGNORE_TIMER_RESOLUTION
    NumPut("uint", 0, powerThrottling, 8)          ; StateMask = 0 (Unconstrained max performance)
    DllCall("kernel32\SetProcessInformation", "ptr", hProcess, "int", 4, "ptr", powerThrottling, "uint", 12)
}

; 2. Enforce Hard Minimum Working Set Quota
; Prevents Windows Virtual Memory Manager from trimming process memory into standby/pagefile during idle
try {
    ; QUOTA_LIMITS_HARDWS_MIN_ENABLE (0x00000001) | QUOTA_LIMITS_HARDWS_MAX_DISABLE (0x00000008)
    minWS := 32 * 1024 * 1024   ; 32 MB hard minimum working set
    maxWS := 256 * 1024 * 1024  ; 256 MB maximum working set
    DllCall("kernel32\SetProcessWorkingSetSizeEx", "ptr", hProcess, "uptr", minWS, "uptr", maxWS, "uint", 0x00000001 | 0x00000008)
}

; 3. Elevate Input Thread Priority to Highest
; Guarantees immediate timeslice scheduling ahead of background threads
try {
    hThread := DllCall("kernel32\GetCurrentThread", "ptr")
    DllCall("kernel32\SetThreadPriority", "ptr", hThread, "int", 2) ; THREAD_PRIORITY_HIGHEST = 2
}

A_MaxHotkeysPerInterval := 5000
A_HotkeyInterval := 2000
OnError(LogError)
LogError(thrown, mode) {
    FileAppend("Error: " . thrown.Message . "`nFile: " . thrown.File . "`nLine: " . thrown.Line . "`n", A_ScriptDir . "\error.log")
}
OnExit(OnScriptExit)
OnScriptExit(ExitReason, ExitCode) {
    try DllCall("winmm\timeEndPeriod", "uint", 1)
    try WebViewGuiManager.SaveWindowGeometry()
    try WebViewGuiManager.Cleanup()
    try InterceptionDriver.Cleanup()
    try GdipHelper.Shutdown()
    FileAppend(FormatTime(, "yyyy-MM-dd HH:mm:ss") . " | SCRIPT EXIT: Reason=" . ExitReason . ", Code=" . ExitCode . "`n", A_ScriptDir . "\webview_debug.log")
}

/**
 * MY MOUSE MY CHOICE — ADVANCED AHK v2 CONTROLLER
 * Universal multi-button mouse customization, profiles, and macro execution engine.
 * 
 * Hardware buttons mapped via Onboard Memory / Virtual Keys (F13 - F24):
 *   - Button 3: Middle Click (Mouse 3)             -> F13
 *   - Button 4: Back Button Click (Mouse 4)        -> F14
 *   - Button 5: B-Shift Layer Modifier             -> F15 (B-Shift Secondary Layer)
 *   - Button 6: Forward Button Click (Mouse 5)     -> F16
 *   - Button 7: Tilt Left                          -> F17
 *   - Button 8: Tilt Right                         -> F18
 *   - Button 9: Cycle Profiles                     -> F19
 *   - Button 10: Extra Button 1 (DPI Up / Top)     -> F20
 *   - Button 11: Extra Button 2 (DPI Down / Bottom)-> F21
 *   - Custom Buttons: Extra Hardware Keys          -> F22 - F24
 */

; Include modular libraries
#Include "lib\OSD.ahk"
#Include "lib\ProfileEngine.ahk"
#Include "lib\LogitechHID.ahk"
#Include "lib\OMMHelper.ahk"
#Include "lib\FocusFollowsMouse.ahk"
#Include "lib\GuiManager.ahk"
#Include "lib\WebViewGuiManager.ahk"
#Include "lib\QuickRemap.ahk"
#Include "lib\InterceptionDriver.ahk"
#Include "lib\StartupManager.ahk"
#Include "lib\SnapTap.ahk"
#Include "lib\GlobalShortcuts.ahk"

; --- Application Initialization ---
A_IconTip := "My Mouse My Choice"
iconFile := A_ScriptDir . "\assets\app.ico"
if FileExist(iconFile) {
    try TraySetIcon(iconFile)
}

; Initialize profile mappings from settings
ProfileEngine.Init(ConfigFile)
FocusFollowsMouse.Init(ConfigFile)
InterceptionDriver.Init(ConfigFile)
SnapTap.Init()
GlobalShortcuts.Init(ConfigFile)

; Load configuration if available
InitialProfile := IniRead(ConfigFile, "General", "DefaultProfile", "Desktop")
ProfileEngine.SetProfile(InitialProfile)

AlwaysOnTopPref := IniRead(ConfigFile, "General", "AlwaysOnTop", "1")
WebViewGuiManager.IsAlwaysOnTop := (AlwaysOnTopPref = "1")
GuiManager.IsAlwaysOnTop := (AlwaysOnTopPref = "1")

; Setup System Tray Menu
ProfileEngine.OnProfilesListChanged := (*) => SetupTrayMenu()
ProfileEngine.OnMasterSuspensionChanged := (*) => SetupTrayMenu()
SetupTrayMenu()

; Check if launched with /minimized or /startup argument
isMinimized := false
for arg in A_Args {
    if (arg = "/minimized" || arg = "/startup" || arg = "-minimized" || arg = "-startup") {
        isMinimized := true
        break
    }
}

if (!isMinimized) {
    OSD.Show("My Mouse My Choice Active", "Profile: " . ProfileEngine.CurrentProfile . " (Ready)")
    WebViewGuiManager.Show()
} else {
    if (OSD.Enabled)
        OSD.Show("My Mouse My Choice", "Started in tray (Profile: " . ProfileEngine.CurrentProfile . ")")
}

; Global shortcuts (Quick Remap, Create Profile, Toggle Studio, Killswitch)
; are dynamically registered and managed by GlobalShortcuts.Init(ConfigFile)

; --- Tray Menu Setup ---
SetupTrayMenu() {
    Tray := A_TrayMenu
    Tray.Delete()

    ksLabel := "Master App Killswitch (" . GlobalShortcuts.FormatDisplay(GlobalShortcuts.Current["masterKillswitch"]) . ")"
    qrLabel := "Live Quick Remap (" . GlobalShortcuts.FormatDisplay(GlobalShortcuts.Current["quickRemap"]) . ")"
    stLabel := "Open Studio (" . GlobalShortcuts.FormatDisplay(GlobalShortcuts.Current["toggleStudio"]) . ")"

    Tray.Add(ksLabel, (*) => ProfileEngine.ToggleMasterSuspension())
    if (ProfileEngine.IsMasterSuspended) {
        Tray.Check(ksLabel)
    }
    Tray.Add() ; Separator

    Tray.Add(qrLabel, (*) => QuickRemap.Start())
    Tray.Add(stLabel, (*) => ToggleStudioWindow())
    Tray.Add("Auto-Switch App Profiles", (*) => ToggleAutoSwitch())
    if (ProfileEngine.AutoSwitchEnabled) {
        Tray.Check("Auto-Switch App Profiles")
    }
    Tray.Add("Run at Windows Startup", (*) => ToggleStartupFromTray())
    if (StartupManager.IsEnabled()) {
        Tray.Check("Run at Windows Startup")
    }
    
    Tray.Add() ; Separator
    
    ; Add profiles submenu
    ProfileMenu := Menu()
    for prof in ProfileEngine.Profiles {
        ProfileMenu.Add(prof, OnSelectProfileFromTray)
        if (prof = ProfileEngine.CurrentProfile) {
            ProfileMenu.Check(prof)
        }
    }
    Tray.Add("Select Profile", ProfileMenu)
    
    Tray.Add("Create Profile for Active App (Ctrl+Shift+F2)", (*) => ProfileEngine.CreateProfileFromFocusedWindow())
    Tray.Add() ; Separator
    
    Tray.Add("Release Stuck Keys", (*) => ProfileEngine.EmergencyUnstick())
    Tray.Add("Reset Mouse Layout", (*) => OnResetMouseVisual())
    Tray.Add("Reload Controller", (*) => Reload())
    Tray.Add("Exit", (*) => ExitApp())
    
    Tray.Default := "Open Studio (Ctrl+Shift+F3)"
}

ToggleStudioWindow() {
    WebViewGuiManager.Toggle()
}

ToggleAutoSwitch() {
    ProfileEngine.AutoSwitchEnabled := !ProfileEngine.AutoSwitchEnabled
    ProfileEngine.SaveProfileConfig()
    try WebViewGuiManager.PostMessage(Map("type", "autoSwitchChanged", "enabled", ProfileEngine.AutoSwitchEnabled ? true : false))
    SetupTrayMenu()
    OSD.Show("Auto-Switch: " . (ProfileEngine.AutoSwitchEnabled ? "Enabled" : "Disabled"), "Window focus tracking")
}

ToggleStartupFromTray() {
    newVal := !StartupManager.IsEnabled()
    StartupManager.SetEnabled(newVal, ConfigFile)
    SetupTrayMenu()
    if (OSD.Enabled)
        OSD.Show("Windows Startup", newVal ? "Enabled (Runs at Login)" : "Disabled")
    try WebViewGuiManager.PostMessage(Map(
        "type", "runAtStartupChanged",
        "enabled", newVal ? true : false
    ))
}

OnSelectProfileFromTray(ItemName, ItemPos, MyMenu) {
    ProfileEngine.SetProfile(ItemName)
    SetupTrayMenu()
    try WebViewGuiManager.PostMessage(Map(
        "type", "profileSwitched",
        "profile", ItemName,
        "mappings", ProfileEngine.GetMappingsForProfile(ItemName),
        "isGShift", ProfileEngine.IsGShiftActive
    ))
}

OnResetMouseVisual() {
    WebViewGuiManager.ResetMouseImage()
    try WebViewGuiManager.PostMessage(Map("type", "mouseImageReset", "mouseImage", ""))
    OSD.Show("Mouse Layout", "Restored default mouse layout diagram")
}

; ========================================================
; QUICK REMAP — STEP 2 MOUSE BUTTON INTERCEPT
; Captures whichever mouse button is pressed for remapping
; ========================================================
#HotIf QuickRemap.IsWaitingForButton()

*F13::QuickRemap.OnMouseButtonEvent("Middle", true)
*F13 Up::QuickRemap.OnMouseButtonEvent("Middle", false)

*F14::QuickRemap.OnMouseButtonEvent("Back", true)
*F14 Up::QuickRemap.OnMouseButtonEvent("Back", false)

*F15::QuickRemap.OnMouseButtonEvent("DpiShift", true)
*F15 Up::QuickRemap.OnMouseButtonEvent("DpiShift", false)

*F16::QuickRemap.OnMouseButtonEvent("Forward", true)
*F16 Up::QuickRemap.OnMouseButtonEvent("Forward", false)

*F17::QuickRemap.OnMouseButtonEvent("TiltLeft", true)
*F17 Up::QuickRemap.OnMouseButtonEvent("TiltLeft", false)

*F18::QuickRemap.OnMouseButtonEvent("TiltRight", true)
*F18 Up::QuickRemap.OnMouseButtonEvent("TiltRight", false)

*F19::QuickRemap.OnMouseButtonEvent("ProfileCycle", true)
*F19 Up::QuickRemap.OnMouseButtonEvent("ProfileCycle", false)

*F20::QuickRemap.OnMouseButtonEvent("G8", true)
*F20 Up::QuickRemap.OnMouseButtonEvent("G8", false)

*F21::QuickRemap.OnMouseButtonEvent("G7", true)
*F21 Up::QuickRemap.OnMouseButtonEvent("G7", false)

*F22::QuickRemap.OnMouseButtonEvent("F22", true)
*F22 Up::QuickRemap.OnMouseButtonEvent("F22", false)

*F23::QuickRemap.OnMouseButtonEvent("F23", true)
*F23 Up::QuickRemap.OnMouseButtonEvent("F23", false)

*F24::QuickRemap.OnMouseButtonEvent("F24", true)
*F24 Up::QuickRemap.OnMouseButtonEvent("F24", false)

*WheelUp::QuickRemap.OnMouseButtonEvent("WheelUp", true)
*WheelDown::QuickRemap.OnMouseButtonEvent("WheelDown", true)

*MButton::QuickRemap.OnMouseButtonEvent("Middle", true)
*MButton Up::QuickRemap.OnMouseButtonEvent("Middle", false)

*XButton1::QuickRemap.OnMouseButtonEvent("Back", true)
*XButton1 Up::QuickRemap.OnMouseButtonEvent("Back", false)

*XButton2::QuickRemap.OnMouseButtonEvent("Forward", true)
*XButton2 Up::QuickRemap.OnMouseButtonEvent("Forward", false)

*LButton::QuickRemap.OnMouseButtonEvent("LeftClick", true)
*LButton Up::QuickRemap.OnMouseButtonEvent("LeftClick", false)

*RButton::QuickRemap.OnMouseButtonEvent("RightClick", true)
*RButton Up::QuickRemap.OnMouseButtonEvent("RightClick", false)

#HotIf

; ========================================================
; QUICK REMAP — STEP 3 MOUSE CLICKS IN COMBINATION
; Supports injecting mouse clicks into combination (e.g. Ctrl + Left Click)
; ========================================================
#HotIf QuickRemap.IsWaitingForKey()

*LButton::QuickRemap.OnMouseButtonInCombo("LButton")
*RButton::QuickRemap.OnMouseButtonInCombo("RButton")
*MButton::QuickRemap.OnMouseButtonInCombo("MButton")
*XButton1::QuickRemap.OnMouseButtonInCombo("XButton1")
*XButton2::QuickRemap.OnMouseButtonInCombo("XButton2")

#HotIf

; ========================================================
; QUICK REMAP — CANCEL (ESCAPE)
; ========================================================
#HotIf QuickRemap.IsActive

*Escape::QuickRemap.Cancel()

#HotIf

; ========================================================
; HARDWARE INTERCEPT HOTKEYS (F13 - F21)
; Synchronized with Onboard Memory Hardware Profile
; Active whenever keystroke recording modal is NOT open
; ========================================================
#HotIf !GuiManager.IsRecording() && !WebViewGuiManager.IsRecording() && !QuickRemap.IsActive

; Button 3: Middle Click (Mouse 3) -> F13
*F13::ProfileEngine.HandleF13_Middle(true)
*F13 Up::ProfileEngine.HandleF13_Middle(false)

; Button 4: Back Button Click (Mouse 4) -> F14
*F14::ProfileEngine.HandleF14_Back(true)
*F14 Up::ProfileEngine.HandleF14_Back(false)

; Button 5: B-Shift Thumb Modifier Button -> F15
*F15::ProfileEngine.HandleF15_DpiShift(true)
*F15 Up::ProfileEngine.HandleF15_DpiShift(false)

; Button 6: Forward Button Click (Mouse 5) -> F16
*F16::ProfileEngine.HandleF16_Forward(true)
*F16 Up::ProfileEngine.HandleF16_Forward(false)

; Button 7: Tilt Left -> F17
*F17::ProfileEngine.HandleF17_TiltLeft(true)
*F17 Up::ProfileEngine.HandleF17_TiltLeft(false)

; Button 8: Tilt Right -> F18
*F18::ProfileEngine.HandleF18_TiltRight(true)
*F18 Up::ProfileEngine.HandleF18_TiltRight(false)

; Button 9: Cycle Profiles -> F19
*F19::ProfileEngine.HandleF19_ProfileCycle(true)
*F19 Up::ProfileEngine.HandleF19_ProfileCycle(false)

; Button 10: Extra Button 1 (DPI Up / Top) -> F20
*F20::ProfileEngine.HandleF20_G8(true)
*F20 Up::ProfileEngine.HandleF20_G8(false)

; Button 11: Extra Button 2 (DPI Down / Bottom) -> F21
*F21::ProfileEngine.HandleF21_G7(true)
*F21 Up::ProfileEngine.HandleF21_G7(false)

; Additional Virtual Keys for Custom Buttons (F22 - F24)
*F22::ProfileEngine.HandleFKey("F22", true)
*F22 Up::ProfileEngine.HandleFKey("F22", false)

*F23::ProfileEngine.HandleFKey("F23", true)
*F23 Up::ProfileEngine.HandleFKey("F23", false)

*F24::ProfileEngine.HandleFKey("F24", true)
*F24 Up::ProfileEngine.HandleFKey("F24", false)

#HotIf

; ========================================================
; NATIVE MOUSE BUTTON INTERCEPT (Direct Hardware Key Mapping)
; Active when buttons are mapped directly to their original hardware keys
; (MButton, XButton1, XButton2, WheelLeft, WheelRight) instead of F-keys
; ========================================================
#HotIf !GuiManager.IsRecording() && !WebViewGuiManager.IsRecording() && !QuickRemap.IsActive && ProfileEngine.HasHardwareKey("MButton")
*MButton::ProfileEngine.HandleHardwareKey("MButton", true)
*MButton Up::ProfileEngine.HandleHardwareKey("MButton", false)
#HotIf

#HotIf !GuiManager.IsRecording() && !WebViewGuiManager.IsRecording() && !QuickRemap.IsActive && ProfileEngine.HasHardwareKey("XButton1")
*XButton1::ProfileEngine.HandleHardwareKey("XButton1", true)
*XButton1 Up::ProfileEngine.HandleHardwareKey("XButton1", false)
#HotIf

#HotIf !GuiManager.IsRecording() && !WebViewGuiManager.IsRecording() && !QuickRemap.IsActive && ProfileEngine.HasHardwareKey("XButton2")
*XButton2::ProfileEngine.HandleHardwareKey("XButton2", true)
*XButton2 Up::ProfileEngine.HandleHardwareKey("XButton2", false)
#HotIf

#HotIf !GuiManager.IsRecording() && !WebViewGuiManager.IsRecording() && !QuickRemap.IsActive && ProfileEngine.HasHardwareKey("WheelLeft")
*WheelLeft::ProfileEngine.HandleHardwareKey("WheelLeft", true)
#HotIf

#HotIf !GuiManager.IsRecording() && !WebViewGuiManager.IsRecording() && !QuickRemap.IsActive && ProfileEngine.HasHardwareKey("WheelRight")
*WheelRight::ProfileEngine.HandleHardwareKey("WheelRight", true)
#HotIf

; ========================================================
; SCROLL WHEEL INTERCEPT (No F-Key Required)
; Dispatches based on active profile & B-Shift layer
; ========================================================
#HotIf !GuiManager.IsRecording() && !WebViewGuiManager.IsRecording() && !QuickRemap.IsActive && ProfileEngine.NeedsWheelIntercept()

*WheelUp::ProfileEngine.DispatchWheel("Up")
*WheelDown::ProfileEngine.DispatchWheel("Down")

#HotIf

; ========================================================
; B-SHIFT LEFT & RIGHT CLICK INTERCEPT (#HotIf)
; Active ONLY when B-Shift is ON and a custom mapping exists
; Normal layer is NEVER intercepted, guaranteeing normal clicking
; ========================================================
#HotIf !GuiManager.IsRecording() && !WebViewGuiManager.IsRecording() && !QuickRemap.IsActive && ProfileEngine.NeedsLeftClickIntercept()

*LButton::ProfileEngine.HandleLeftClick(true)
*LButton Up::ProfileEngine.HandleLeftClick(false)

#HotIf

#HotIf !GuiManager.IsRecording() && !WebViewGuiManager.IsRecording() && !QuickRemap.IsActive && ProfileEngine.NeedsRightClickIntercept()

*RButton::ProfileEngine.HandleRightClick(true)
*RButton Up::ProfileEngine.HandleRightClick(false)

#HotIf

; ========================================================
; NATIVE PASS-THROUGH MONITORING (Left, Right, Wheel)
; Passes native clicks/scrolls directly to Windows while
; highlighting the buttons in the Studio hardware diagram
; ========================================================
#HotIf WebViewGuiManager.IsStudioVisible() && !GuiManager.IsRecording() && !WebViewGuiManager.IsRecording() && !QuickRemap.IsActive && !ProfileEngine.NeedsLeftClickIntercept() && !ProfileEngine.RapidFireEnabled

~*LButton::
{
    if (!ProfileEngine.IsExecutingMacro)
        ProfileEngine.NotifyButton("LeftClick", true)
}
~*LButton Up::
{
    if (!ProfileEngine.IsExecutingMacro)
        ProfileEngine.NotifyButton("LeftClick", false)
}

#HotIf WebViewGuiManager.IsStudioVisible() && !GuiManager.IsRecording() && !WebViewGuiManager.IsRecording() && !QuickRemap.IsActive && !ProfileEngine.NeedsRightClickIntercept()

~*RButton::
{
    if (!ProfileEngine.IsExecutingMacro)
        ProfileEngine.NotifyButton("RightClick", true)
}
~*RButton Up::
{
    if (!ProfileEngine.IsExecutingMacro)
        ProfileEngine.NotifyButton("RightClick", false)
}

#HotIf WebViewGuiManager.IsStudioVisible() && !GuiManager.IsRecording() && !WebViewGuiManager.IsRecording() && !QuickRemap.IsActive && !ProfileEngine.NeedsWheelIntercept()

~*WheelUp::ProfileEngine.NotifyWheel("WheelUp")
~*WheelDown::ProfileEngine.NotifyWheel("WheelDown")

#HotIf

; ========================================================
; RAPID-FIRE AUTO-CLICKER (#HotIf)
; Active only when Rapid-Fire mode is toggled ON (in Gaming profile)
; ========================================================
#HotIf ProfileEngine.RapidFireEnabled

*LButton::
{
    ProfileEngine.RapidFireActive := true
    SetTimer(ProfileEngine.rapidFireFn, ProfileEngine.RapidFireInterval)
    KeyWait("LButton")
    ProfileEngine.RapidFireActive := false
}

#HotIf
; ========================================================
; SNAP TAP / SOCD A/D STRAFE CLEANER (#HotIf)
; Active only when Snap Tap is toggled ON in Settings
; ========================================================
#HotIf SnapTap.IsActive() && !ProfileEngine.IsMasterSuspended && !GuiManager.IsRecording() && !WebViewGuiManager.IsRecording() && !QuickRemap.IsActive
~*a::SnapTap.OnADown()
~*a up::SnapTap.OnAUp()
~*d::SnapTap.OnDDown()
~*d up::SnapTap.OnDUp()
#HotIf
