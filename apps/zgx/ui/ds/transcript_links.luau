-- Transcript destinations are explicit; previews retain Links.open's preference.
local Links = require("@ds/links")
local locale = require("@self/locale")

local M = {}

function M.click(target: string, ctrl: boolean, open: ((string, boolean?) -> ())?): boolean
	if Links.web(target) then
		if ctrl then
			Links.last:set(`system:{target}`)
			return false -- The span's href performs the system open, once.
		end
		local panel = Links.panel or Links.opener
		if panel then
			panel(target)
		end
		Links.last:set(`app:{target}`)
	elseif open then
		open(target, ctrl)
	end
	return true
end

function M.menu(target: string): { Links.Entry }
	local entries: { Links.Entry } = {
		{ label = locale.s("ds.links.open"), icon = "arrow-up-right", on_select = function()
			M.click(target, false, nil)
		end },
	}
	if Links.system then
		table.insert(entries, { label = locale.s("ds.links.open_outside"), icon = "global", on_select = function()
			Links.outside(target)
		end })
	end
	if Links.can_copy then
		table.insert(entries, { label = locale.s("ds.links.copy_link"), icon = "copy", on_select = function()
			Links.copy(target)
		end })
	end
	return entries
end

return M
