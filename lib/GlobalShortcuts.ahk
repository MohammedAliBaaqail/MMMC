#Requires AutoHotkey v2.0

/**
 * GlobalShortcuts — Configurable System-Wide Hotkeys
 * Manages dynamic registration, INI persistence, and >= 3-key validation
 * for the 4 main global shortcuts (Quick Remap, Create Profile, Toggle Studio, Killswitch).
 */
class GlobalShortcuts {
    static ConfigPath := ""
    static Defaults := Map(
        "quickRemap", "^+F1",
        "createProfile", "^+F2",
        "toggleStudio", "^+F3",
        "masterKillswitch", "^+F4",
        "quickRemapBShift", "^+F5"
    )
    static Current := Map(
        "quickRemap", "^+F1",
        "createProfile", "^+F2",
        "toggleStudio", "^+F3",
        "masterKillswitch", "^+F4",
        "quickRemapBShift", "^+F5"
    )
    static RegisteredKeys := []

    static Init(iniPath) {
        this.ConfigPath := iniPath
        for id, defVal in this.Defaults {
            val := Trim(IniRead(this.ConfigPath, "Shortcuts", id, defVal))
            if (this.CountKeys(val) >= 3) {
                this.Current[id] := val
            } else {
                this.Current[id] := defVal
            }
        }
        this.RegisterAll()
    }

    static CountKeys(ahkKey) {
        if (ahkKey == "")
            return 0
        s := Trim(ahkKey)
        mods := 0
        while (StrLen(s) > 1) {
            ch := SubStr(s, 1, 1)
            if (ch == "^" || ch == "!" || ch == "+" || ch == "#") {
                mods++
                s := SubStr(s, 2)
            } else {
                break
            }
        }
        if (s == "")
            return 0
        return mods + 1
    }

    static FormatDisplay(ahkKey) {
        s := Trim(ahkKey)
        parts := []
        while (StrLen(s) > 1) {
            ch := SubStr(s, 1, 1)
            if (ch == "^") {
                parts.Push("Ctrl")
                s := SubStr(s, 2)
            } else if (ch == "!") {
                parts.Push("Alt")
                s := SubStr(s, 2)
            } else if (ch == "+") {
                parts.Push("Shift")
                s := SubStr(s, 2)
            } else if (ch == "#") {
                parts.Push("Win")
                s := SubStr(s, 2)
            } else {
                break
            }
        }
        if (s != "") {
            if (StrLen(s) == 1)
                s := StrUpper(s)
            parts.Push(s)
        }
        out := ""
        for i, p in parts {
            out .= (i > 1 ? "+" : "") . p
        }
        return out
    }

    static UnregisterAll() {
        for hk in this.RegisteredKeys {
            try Hotkey(hk, "Off")
        }
        this.RegisteredKeys := []
    }

    static RegisterAll() {
        this.UnregisterAll()

        this._Bind("quickRemap", (*) => QuickRemap.Start(), false)
        this._Bind("createProfile", (*) => ProfileEngine.CreateProfileFromFocusedWindow(), false)
        this._Bind("toggleStudio", (*) => ToggleStudioWindow(), true)
        this._Bind("masterKillswitch", (*) => ProfileEngine.ToggleMasterSuspension(), true)
    }

    static _Bind(id, callback, suspendExempt := false) {
        ahkKey := this.Current.Has(id) ? this.Current[id] : this.Defaults[id]
        if (this.CountKeys(ahkKey) < 3)
            ahkKey := this.Defaults[id]

        opt := suspendExempt ? "On S" : "On"
        try {
            Hotkey("*" . ahkKey, callback, opt)
            this.RegisteredKeys.Push("*" . ahkKey)
        } catch {
            ; Fallback to default if invalid key syntax
            defKey := this.Defaults[id]
            this.Current[id] := defKey
            try {
                Hotkey("*" . defKey, callback, opt)
                this.RegisteredKeys.Push("*" . defKey)
            }
        }
    }

    static UpdateShortcuts(newMap) {
        if (!IsObject(newMap))
            return false

        ; Validate all entries have >= 3 keys and no duplicates
        seen := Map()
        validated := Map()
        for id, defVal in this.Defaults {
            val := newMap.Has(id) ? Trim(String(newMap[id])) : this.Current[id]
            if (this.CountKeys(val) < 3)
                return false
            lowerVal := StrLower(val)
            if (seen.Has(lowerVal))
                return false
            seen[lowerVal] := true
            validated[id] := val
        }

        for id, val in validated {
            this.Current[id] := val
            if (this.ConfigPath != "") {
                try IniWrite(val, this.ConfigPath, "Shortcuts", id)
            }
        }

        this.RegisterAll()
        try SetupTrayMenu()
        return true
    }

    static ResetDefaults() {
        return this.UpdateShortcuts(this.Defaults)
    }

    static Matches(id, modifiersMap, mainKeyName) {
        ahkKey := this.Current.Has(id) ? this.Current[id] : (this.Defaults.Has(id) ? this.Defaults[id] : "")
        if (ahkKey == "" || mainKeyName == "")
            return false

        s := Trim(ahkKey)
        reqCtrl := false, reqAlt := false, reqShift := false, reqWin := false
        while (StrLen(s) > 1) {
            ch := SubStr(s, 1, 1)
            if (ch == "^") {
                reqCtrl := true
                s := SubStr(s, 2)
            } else if (ch == "!") {
                reqAlt := true
                s := SubStr(s, 2)
            } else if (ch == "+") {
                reqShift := true
                s := SubStr(s, 2)
            } else if (ch == "#") {
                reqWin := true
                s := SubStr(s, 2)
            } else {
                break
            }
        }

        hasCtrl := modifiersMap.Has("Ctrl") ? true : false
        hasAlt := modifiersMap.Has("Alt") ? true : false
        hasShift := modifiersMap.Has("Shift") ? true : false
        hasWin := modifiersMap.Has("Win") ? true : false

        if (reqCtrl != hasCtrl || reqAlt != hasAlt || reqShift != hasShift || reqWin != hasWin)
            return false

        normMain := StrLower(Trim(mainKeyName))
        normTarget := StrLower(Trim(s))
        if (normTarget == "pgup")
            normTarget := "pgup"
        else if (normTarget == "pgdn")
            normTarget := "pgdn"
        return (normMain == normTarget)
    }

    static Export() {
        out := Map()
        for id, ahkKey in this.Current {
            out[id] := Map(
                "ahk", ahkKey,
                "display", this.FormatDisplay(ahkKey)
            )
        }
        return out
    }
}
