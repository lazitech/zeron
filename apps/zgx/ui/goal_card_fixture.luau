local root = require("./panel_home_fixture")
local store = require("@app/screens/chat/store") :: any
local sent = ui.state("goal_card_sent", nil :: any)
local send = store.send
local fails = ui.state("goal_card_send_fails", false)
store.send = function(req: any): any
	sent:set(req)
	if fails:peek() then
		return { after = function(_self: any, _done: any, failed: any)
			ui.after(0, function() failed({ message = "Codex goal unavailable" }) end)
		end }
	end
	return send(req)
end
return root
