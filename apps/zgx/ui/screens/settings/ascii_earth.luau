local ds = require("@ds")
local appearance = require("@app/screens/shell/appearance")
local earth = require("@app/screens/shell/ascii_earth")
local host = require("@app/screens/settings/host")
local route = require("@app/screens/shell/route")
local search = require("@app/screens/settings/search")

local M = {}

function M.Rows(): Node
	-- Settings can stay mounted behind another route. Read again on each visit;
	-- status never starts a network request, even with live updates enabled.
	ui.effect(function()
		local now = route.current:get()
		if now.name ~= "settings" or now.page ~= "appearance" then return end
		if not appearance.earth_enabled:get() then return end
		host.call("ascii_earth.status"):after(function(source: any)
			if type(source) == "table" then earth.source:set(source) end
		end, function() end)
	end)
	return ui.column {
		w_full = true,
		search.anchor("ascii_earth", ds.Settings.Row {
			label = ui.t("settings.appearance.earth.label"),
			description = ui.t("settings.appearance.earth.description"),
			control = ds.Switch {
				value = appearance.earth_enabled, label = ui.t("settings.appearance.earth.label"),
				on_change = appearance.use_earth,
			},
		}),
		ui.show(function(): boolean return appearance.earth_enabled:get() end, ui.column {
			w_full = true,
			search.anchor("ascii_earth_live", ds.Settings.Row {
				label = ui.t("settings.appearance.earth.live"),
				description = ui.t("settings.appearance.earth.live_description"),
				control = ds.Switch { value = appearance.earth_live, label = ui.t("settings.appearance.earth.live") },
			}),
			ui.column {
				w_full = true, px = ds.Settings.inset(), pb = "$space.4", gap = "$space.1",
				ui.text { earth.source_text, text_size = "$font.size.sm", color = "$text.secondary", wrap = true },
				ui.text { ui.t("settings.appearance.earth.attribution"), text_size = "$font.size.xs", color = "$text.secondary", wrap = true },
			},
		}),
	}
end

return M
