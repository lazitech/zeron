-- Real lane composer with the existing isolated lane send stubs.
local root = require("./lanes_fixture")
local lanes = require("@app/screens/chat/lanes")
local choice = ui.state("choice_side_question", nil :: any)
ui.command { id = "side_choice", title = "A Codex follow-up question in the lane", run = function()
	local view = lanes.view("tab1")
	local s = table.clone(view.session:peek())
	s.choice = choice:peek()
	s.running = s.choice.kind == "async"
	view.session:set(s)
end }
return root
