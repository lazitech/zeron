-- One photograph behind the entire shell. Chrome occupies disjoint rectangles:
-- the title strip spans the window; the sidebar starts below that strip.
local ds = require("@ds")
local photo_glass = require("@ds/photo_glass")
local appearance = require("@app/screens/shell/appearance")
local route = require("@app/screens/shell/route")
local view = require("@app/screens/shell/view")
local preview = require("@app/screens/settings/wallpaper_preview")

local M = {}
local picture = preview.current

function M.active(): boolean
	return route.current:get().name == "home" and appearance.showing:get() == "image" and picture() ~= nil
end

local function surface(props: any): Node
	props.pointer_events = "none"
	-- Over the photograph the glass blurs the app's own pixels, so it stays
	-- frosted even when the window's see-through material is off.
	props.bg = function(): string
		return if photo_glass.allowed() then "$zeron.composer.tint" else "$zeron.composer.solid"
	end
	props.backdrop_blur = function(): any
		return if photo_glass.allowed() then "$zeron.wallpaper.blur" else 0
	end
	props.border_color = "$zeron.composer.edge"
	return ui.div(props)
end

function M.View(): Node
	require("@app/screens/settings/wallpaper_migration").start()
	return ui.div {
		id = "homepage-wallpaper",
		absolute = true, left = 0, right = 0, top = 0, bottom = 0,
		pointer_events = "none",
		ds.Wallpaper {
			shown = M.active,
			effect = appearance.effect,
			faded = function(): boolean return false end,
			picture = picture,
			key = function(): string
				local image = picture()
				if appearance.showing:get() ~= "image" or not image then return "" end
				return `image:{image.x}:{image.y}:{image.zoom}:{image.path}`
			end,
			content = function(): Node
				local image = picture()
				return ds.wallpaper.Picture { src = image.path, w = image.w, h = image.h, x = image.x, y = image.y, zoom = image.zoom }
			end,
		},
		-- No exit transition: backdrop blur must be removed, not hidden by opacity.
		ui.presence(function(): string return if M.active() then "photo" else "none" end, function(kind: string): Node
			if kind ~= "photo" then return ui.div {} end
			return ui.div {
				absolute = true, left = 0, right = 0, top = 0, bottom = 0,
				pointer_events = "none",
				surface {
					id = "homepage-title-glass",
					absolute = true, left = 0, right = 0, top = 0,
					h = ds.TitleBar.bar_height,
					border = 1,
				},
				surface {
					id = "homepage-sidebar-glass",
					absolute = true, left = 0, bottom = 0,
					top = ds.TitleBar.bar_height,
					w = function(): number return view.sidebar_shown:get() end,
					hidden = function(): boolean return view.sidebar_shown:get() <= 0 end,
					border = 1,
				},
			}
		end),
	}
end

return M
