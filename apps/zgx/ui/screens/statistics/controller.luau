-- A script generation's requests, with a cached snapshot kept across reloads.
local api = require("@app/screens/statistics/api")
local Controller = {}

function Controller.new(): any
	local M = {}
	M.snapshot = ui.state("statistics_snapshot", nil :: any)
	M.loading = ui.state("statistics_loading", false)
	-- Keyed state survives reload, but the old script's promise callbacks do
	-- not. Only this generation's requests may keep the page busy.
	M.loading:set(false)
	M.error = ui.state("statistics_error", nil :: string?)
	local updated_at = ui.state("statistics_updated_at", 0)
	local CACHE_SECONDS = 60

	local function request(action: string)
		if M.loading:peek() then return end
		M.loading:set(true)
		M.error:set(nil)
		api.request(action):after(function(snapshot: any)
			ui.batch(function()
				M.snapshot:set(snapshot)
				updated_at:set(os.time())
				M.loading:set(false)
			end)
		end, function(error: any)
			ui.batch(function()
				M.error:set(if type(error) == "table" then error.message or tostring(error) else tostring(error))
				M.loading:set(false)
			end)
		end)
	end

	function M.load()
		if M.error:peek() == nil and M.snapshot:peek() ~= nil and os.time() - updated_at:peek() < CACHE_SECONDS then return end
		request("stats.load")
	end

	function M.refresh()
		request("stats.refresh")
	end
	return M
end

return Controller
