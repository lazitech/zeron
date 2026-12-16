-- Observe keys that the real answer editor leaves unhandled for text input.
local root = require("./choice_questions_fixture")
local keys = ui.state("choice_unhandled_keys", {} :: { string })
return ui.overlay {
	w_full = true,
	h_full = true,
	on_key = function(e)
		keys:push(e.key)
		return false
	end,
	root,
}
