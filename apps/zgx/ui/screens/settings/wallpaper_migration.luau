-- Import only from this engine profile. Staging never reaches into ~/.zeron.
local appearance = require("@app/screens/shell/appearance")
local host = require("@app/screens/settings/host")
local migrated = ui.persist("wallpaper_library_migrated", false)
local pending = false
local M = {}

function M.start()
	if migrated:peek() or pending then return end
	if appearance.image:peek() ~= nil or appearance.wallpaper:peek() ~= "none" or appearance.plugin:peek() ~= "" then
		migrated:set(true)
		return
	end
	pending = true
	local revision = appearance.revision:peek()
	host.call("wallpaper.legacy"):after(function(old: any)
		pending = false
		migrated:set(true)
		if not old or not old.path then return end
		if appearance.revision:peek() ~= revision or appearance.image:peek() ~= nil or appearance.wallpaper:peek() ~= "none" or appearance.plugin:peek() ~= "" then
			host.invoke("wallpaper.forget", { path = old.path })
			return
		end
		ui.batch(function()
			appearance.image:set({ path = old.path, name = old.name, source = old.source, w = old.w, h = old.h, x = old.x, y = old.y, zoom = old.zoom })
			appearance.effect:set(old.effect)
			appearance.choose("image")
			local library = require("@app/screens/settings/wallpaper_library")
			if old.folder and library.folder:peek() == "" then library.folder:set(old.folder) end
		end)
	end, function() pending = false end)
end

return M
