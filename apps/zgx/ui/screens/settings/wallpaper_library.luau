-- Folder-backed wallpaper gallery. The host scans and decodes on a worker.
local ds = require("@ds")
local appearance = require("@app/screens/shell/appearance")
local host = require("@app/screens/settings/host")
local wallpaper = require("@app/screens/settings/wallpaper")
local search = require("@app/screens/settings/search")

local M = {}
M.folder = ui.persist("wallpaper_library_folder", "")
M.folder_revision = ui.state("wallpaper_library_folder_revision", 0)
M.entries = ui.state("wallpaper_library_entries", {} :: { any })
M.status = ui.state("wallpaper_library_status", "")
local generation = 0

function M.refresh()
	generation += 1
	local request = generation
	local folder = M.folder:peek()
	M.status:set("loading")
	host.call("wallpaper.library", { folder = folder }):after(function(result: any)
		if request ~= generation then return end
		if type(result) ~= "table" then
			M.status:set("failed")
			return
		end
		ui.batch(function()
			if folder == "" and type(result.folder) == "string" then M.folder:set(result.folder) end
			M.entries:set(if type(result.entries) == "table" then result.entries else {})
			M.status:set("ready")
		end)
	end, function()
		if request == generation then
			M.entries:set({})
			M.status:set("failed")
		end
	end)
end

function M.choose_folder()
	host.call("wallpaper.choose_folder", { title = ui.t("settings.appearance.library.choose_folder"):get() }):after(function(path: any)
		if type(path) == "string" and path ~= "" then
			M.set_folder(path)
		end
	end)
end

function M.set_folder(path: string)
	M.folder_revision:add(1)
	-- A pending scan belongs to its folder, including across legacy import.
	generation += 1
	M.folder:set(path)
	if M.status:peek() ~= "" then M.refresh() end
end

function M.choose(entry: any)
	local request = appearance.begin_choice()
	host.call("wallpaper.keep", { path = entry.path }):after(function(kept: any)
		if request ~= appearance.revision:peek() then
			wallpaper.forget_unused(kept.path)
			return
		end
		local was = appearance.image:peek()
		ui.batch(function()
			wallpaper.problem:set("")
			appearance.image:set({ path = kept.path, name = kept.name, w = kept.w, h = kept.h, x = 0.5, y = 0.5, zoom = 1, source = entry.path })
			appearance.choose("image")
		end)
		if was and was.path ~= kept.path then host.invoke("wallpaper.forget", { path = was.path }) end
	end, function(err: any)
		if request ~= appearance.revision:peek() then return end
		local word = if type(err) == "table" then err.message else nil
		wallpaper.problem:set(if word == "invalid" then "settings.appearance.wallpaper.unsupported" else "settings.appearance.wallpaper.couldnt_keep")
	end)
end

local function active(entry: any): boolean
	local image = appearance.image:get()
	return appearance.showing:get() == "image" and image ~= nil and image.source == entry.path
end

local function card(entry: any, _index: number, now: State<any>): Node
	return ui.column {
		w = "$zeron.wallpaper.thumb_width",
		gap = "$space.1",
		ui.button {
			id = `wallpaper-library-{entry.path}`,
			label = function(): string return ui.t("settings.appearance.library.choose", { title = now:get().title }):get() end,
			w = "$zeron.wallpaper.thumb_width", h = "$zeron.wallpaper.thumb_height", relative = true, overflow = "hidden", rounded = "$radius.md",
			border = 1, border_color = function(): string return if active(now:get()) then "$accent" else "$border" end,
			cursor = "pointer",
			on_click = function() M.choose(now:peek()) end,
			ui.image { src = function(): string return now:get().thumbnail end, w_full = true, h_full = true, fit = "cover", aria_hidden = true },
			ui.show(function(): boolean return active(now:get()) end, ui.row {
				id = "wallpaper-library-selected", absolute = true, right = "$space.1", top = "$space.1",
				w = "$zeron.wallpaper.check_size", h = "$zeron.wallpaper.check_size", items = "center", justify = "center", rounded = "$radius.full", bg = "$accent",
				label = ui.t("settings.appearance.library.selected"),
				ds.Icon { name = "check", size = 16, color = "$accent.text" },
			}),
		},
		ui.text { function(): string return now:get().title end, literal = true, text_size = "$font.size.sm", color = "$text.primary", wrap = true },
		ui.text { function(): string return now:get().credit or "" end, literal = true, text_size = "$font.size.xs", color = "$text.secondary", wrap = true },
		ui.show(function(): boolean return type(now:get().source_url) == "string" and now:get().source_url ~= "" end,
			ds.Link {
				ui.t("settings.appearance.library.source"), external = true, size = "sm", tone = "quiet",
				on_click = function() host.invoke("open_url", now:peek().source_url) end,
			}),
	}
end

function M.view(): Node
	return ds.Settings.Section {
		title = ui.t("settings.appearance.library.title"),
		ui.column {
			w_full = true, gap = "$space.3", px = ds.Settings.inset(),
			on_mount = function()
				local status = M.status:peek()
				-- Keyed status survives reload, but its callback does not. Only this
				-- module's generation proves that a scan has actually been started.
				if status == "" or (status == "loading" and generation == 0) then M.refresh() end
			end,
			search.anchor("wallpaper_folder", ui.row {
				w_full = true, items = "center", gap = "$space.2",
				ui.column {
					grow = 1, min_w = 0,
					ui.text { ui.t("settings.appearance.library.folder"), text_size = "$font.size.sm", color = "$text.primary" },
					ui.text { function(): string return M.folder:get() end, literal = true, text_size = "$font.size.xs", color = "$text.secondary", wrap = true },
				},
				ds.Button { ui.t("settings.appearance.library.choose_folder"), tone = "secondary", size = "sm", on_click = M.choose_folder },
				search.anchor("wallpaper_refresh", ds.Button { ui.t("settings.appearance.library.refresh"), tone = "secondary", size = "sm", on_click = M.refresh }, true),
			}),
			ui.show(function(): boolean return wallpaper.problem:get() ~= "" end, ds.Hint { function(): string return wallpaper.problem_text() end }),
			ui.show(function(): boolean return M.status:get() == "loading" end, ds.Hint { ui.t("settings.appearance.library.loading") }),
			ui.show(function(): boolean return M.status:get() == "failed" end, ds.Hint { ui.t("settings.appearance.library.failed") }),
			ui.show(function(): boolean return M.status:get() == "ready" and #M.entries:get() == 0 end, ds.Hint { ui.t("settings.appearance.library.empty") }),
			ui.each(M.entries, card, { key = function(e: any): string return e.path end, direction = "row", flex_wrap = true, gap = "$space.3", w_full = true }),
		},
	}
end

return M
