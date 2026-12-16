-- One bounded source and one file-readability result for every wallpaper view.
local appearance = require("@app/screens/shell/appearance")
local host = require("@app/screens/settings/host")

local M = {}
local rendered = ui.state("wallpaper_preview_render", nil :: any)
local checked = ui.state("wallpaper_preview_checked", nil :: any)
local generation = ui.state("wallpaper_preview_generation", 0)
local requested = ""

ui.effect(function()
	local image = appearance.image:get()
	local effect = appearance.effect:get()
	local key = if image then `{effect}|{image.path}` else ""
	if key == requested then return end
	requested = key
	generation:add(1)
	local request = generation:peek()
	if not image then
		rendered:set(nil)
		checked:set(nil)
		return
	end
	local cached = rendered:peek()
	local validity = checked:peek()
	if cached and cached.source == image.path and cached.effect == effect
		and validity and validity.source == image.path and validity.readable then return end
	host.call("wallpaper.render", { path = image.path, effect = effect }):after(function(result: any)
		if request ~= generation:peek() or not result then return end
		ui.batch(function()
			checked:set({ source = image.path, readable = result.readable ~= false })
			if result.path then
				rendered:set({ source = image.path, effect = effect, path = result.path, w = result.w, h = result.h })
			end
		end)
	end, function() end)
end)

function M.missing(): boolean
	local image = appearance.image:get()
	local result = checked:get()
	return image ~= nil and result ~= nil and result.source == image.path and result.readable == false
end

function M.current(): any
	local image = appearance.image:get()
	local cached = rendered:get()
	if image and cached and cached.source == image.path and cached.effect == appearance.effect:get() and not M.missing() then
		return { path = cached.path, w = cached.w, h = cached.h, x = image.x, y = image.y, zoom = image.zoom }
	end
	-- No view may fall back to the full managed original while preparation waits.
	return nil
end

return M
