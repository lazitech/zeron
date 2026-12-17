-- How the main window looks, as chosen: the colour scheme (setup's own choice, the same setting), and a new chat's wallpaper and its effect.

local state = require("@app/screens/onboarding/state")
local actions = require("@app/screens/onboarding/actions")
local plugins = require("@app/screens/plugins/state")

local M = {}

M.scheme = state.appearance
ui.effect(function()
	actions.apply_scheme(state.appearance:get())
end)

M.SLOT = "new-chat-background"
M.SELECTOR = `#{M.SLOT}`

export type Image = { path: string, name: string, w: number, h: number, x: number, y: number, zoom: number, source: string? }

local EFFECTS = { none = true, dither = true, ascii = true, halftone = true, scanlines = true }

M.wallpaper = ui.persist("shell_wallpaper", "none")
M.image = ui.persist("shell_wallpaper_image", nil :: Image?)
M.effect = ui.persist("shell_wallpaper_effect", "none")
M.plugin = ui.persist("shell_wallpaper_plugin", "")
M.plugin_effect = ui.persist("shell_wallpaper_plugin_effect", "dither")
M.revision = ui.state("shell_wallpaper_revision", 0)
M.source_revision = ui.state("shell_wallpaper_source_revision", 0)
-- A temporary background choice: the photograph and its treatment stay intact.
M.earth_enabled = ui.persist("shell_ascii_earth", false)
M.earth_live = ui.persist("shell_ascii_earth_live", true)
do
	local w = M.wallpaper:peek()
	local id = string.match(w, "^plugin:(.+)$")
	if id then
		M.plugin:set(id)
		M.wallpaper:set(if M.image:peek() then "image" else "none")
	elseif w ~= "none" and w ~= "image" then
		M.wallpaper:set("none")
	end
	for _, e in { M.effect, M.plugin_effect } do
		if not EFFECTS[e:peek()] then
			e:set("none")
		end
	end
end

M.providers = ui.computed(function(): { { id: string, name: string } }
	local out = {}
	for _, p in plugins.list:get() do
		if p.status == "on" and p.ui and p.ui.change then
			for _, at in p.ui.change do
				if at == M.SELECTOR then
					table.insert(out, { id = p.id, name = p.name })
					break
				end
			end
		end
	end
	return out
end)

M.provider = ui.computed(function(): { id: string, name: string }?
	local id = M.plugin:get()
	if id == "" then
		return nil
	end
	for _, p in M.providers:get() do
		if p.id == id then
			return p
		end
	end
	return nil
end)

M.showing = ui.computed(function(): string
	if M.earth_enabled:get() then return "ascii-earth" end
	local p = M.provider:get()
	if p then
		return `plugin:{p.id}`
	end
	if M.wallpaper:get() == "image" and M.image:get() then
		return "image"
	end
	return "none"
end)

function M.effect_now(): string
	return if M.provider:get() then M.plugin_effect:get() else M.effect:get()
end

function M.begin_choice(): number
	M.revision:add(1)
	M.source_revision:add(1)
	return M.revision:peek()
end

function M.use_plugin(id: string, on: boolean)
	M.begin_choice()
	if on then
		M.earth_enabled:set(false)
		M.plugin:set(id)
	elseif M.plugin:peek() == id then
		M.plugin:set("")
	end
end

function M.choose(value: string)
	M.begin_choice()
	ui.batch(function()
		M.earth_enabled:set(false)
		M.wallpaper:set(value)
		M.plugin:set("")
	end)
end

function M.use_earth(on: boolean)
	-- Supersede pending file choices, but let migration restore the saved photo
	-- underneath this temporary override, including across reload.
	M.revision:add(1)
	M.earth_enabled:set(on)
end

return M
