-- Personal: a Linux desktop that reports no blur behind windows (GNOME; only
-- Hyprland reports one) shows the desktop raw through a see-through window.
-- There the window's own base (`background`) is opaque, while in-window glass
-- (menus, popovers, dialogs, cards, the homepage over its photograph) still
-- blurs the app's own pixels, as the old app's frosted cards did.
local locale = require("@self/locale")
local material = require("@self/material")

local M = {}

function M.unblurred_desktop(): boolean
	return locale.platform() == "linux" and material.blur:get() == nil
end

function M.theme(): { [string]: any }?
	if not M.unblurred_desktop() then
		return nil
	end
	return { background = "$zeron.window" }
end

return M
