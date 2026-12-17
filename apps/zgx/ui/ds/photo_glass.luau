-- Personal: glass that lies over the homepage's own photograph blurs the app's
-- pixels, not the desktop, so it stays frosted when the window's see-through
-- material ("毛玻璃") is off (GNOME cannot blur behind windows). Only reduced
-- transparency makes it solid.
local material = require("@self/material")
local prefers = require("@self/prefers")

local M = {}

local ok, shared = pcall(ui.shared, "system.reduced_transparency", false)
local system_solid: State<boolean>? = if ok then shared :: any else nil

function M.allowed(): boolean
	return not prefers.reduced_transparency:get() and not (system_solid ~= nil and system_solid:get())
end

-- Frosted where the window is see-through, and over the photograph whenever
-- `over_photo` says it is there.
function M.frosted(over_photo: (() -> boolean)?): boolean
	return material.see_through() or (over_photo ~= nil and over_photo() and M.allowed())
end

return M
