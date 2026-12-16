-- Exercise the real composer without an engine or native Codex process.
local root = require("./chat_fixture")
local store = require("@app/screens/chat/store")
local GoalCommands = require("@app/screens/chat/goal_commands")
local calls = ui.state("goal_send_calls", {} :: { any })
local reject = ui.state("goal_send_reject", nil :: string?)

ui.command {
	id = "goal_open_created",
	title = "Reopen the chat created by a first goal",
	run = function()
		local first = calls:peek()[1]
		if first then require("@app/screens/shell/route").open_session(first.session) end
	end,
}

local Invocations = require("@app/screens/chat/invocations") :: any
Invocations.read = function(_harness: string, _target: any): any
	return { after = function(_: any, done: (any) -> ())
		ui.after(0, function()
			done { rows = { { kind = "command", name = "goal", label = "/goal", detail = "Native goal", link = "[/goal](zeron-invoke:7b226b696e64223a22636f6d6d616e64222c226e616d65223a22676f616c227d)" } } }
		end)
	end }
end

store.catalog:set {
	state = "ready",
	harnesses = { { id = "codex", label = "Codex", mark = "codex" } },
	models = { { value = "codex/test", label = "Test", harness = "codex" } },
}

ui.command {
	id = "goal_running",
	title = "A Codex turn with tools and queued prompts",
	run = function()
		local s = table.clone(store.session:peek() :: any)
		s.harness, s.agent, s.model, s.running = "codex", "codex", "codex/test", true
		s.queue = { { id = "q1", text = "first ordinary" }, { id = "q2", text = "second ordinary" } }
		store.session:set(s)
		store.draft:set { id = "in-flight", text = "Still working", tools = { { id = "tool1", kind = "run", verb = "Run", target = "check", output = "unfinished output" } } }
	end,
}
ui.command {
	id = "goal_skill",
	title = "Remember a selected skill",
	run = function()
		require("@app/screens/chat/invocations").remember({ value = "check", link = "[$check](zeron-invoke:7b226b696e64223a22736b696c6c222c226e616d65223a22636865636b222c2270617468223a222f736b696c6c732f636865636b2f534b494c4c2e6d64227d)" }, "$")
	end,
}
ui.command {
	id = "goal_parser",
	title = "Check command boundaries",
	run = function()
		local results = {}
		for _, text in { "/goal", "  /goal resume", "\n   /goal clear", "/goals", "    /goal", "\t/goal", "explain /goal", "`/goal`", "[/goal](zeron-invoke:7b226b696e64223a22636f6d6d616e64222c226e616d65223a22676f616c227d) pause" } do
			table.insert(results, GoalCommands.is_goal("codex", text))
		end
		table.insert(results, GoalCommands.is_goal("claude-code", "/goal"))
		ui.state("goal_parser_results", {} :: { boolean }):set(results)
	end,
}

local stub = store :: any
local answers = ui.state("goal_question_answers", {} :: { any })
stub.answer = function(id: string, request: string, answer: any)
	answers:push { session = id, request = request, answer = answer }
end
stub.send = function(req: any): any
	calls:push(req)
	return { after = function(_: any, ok: (any) -> (), bad: (any) -> ())
		-- Real actions finish after the ds composer has cleared the editor.
		ui.after(0, function()
			if reject:peek() then
				bad({ message = reject:peek() })
			else
				ok(nil)
			end
		end)
	end }
end

return root
