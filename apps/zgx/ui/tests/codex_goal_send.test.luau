local function open(): any
	local app = mount("goal_send_fixture.luau")
	app:resize(1000, 850)
	app:command("go_s2")
	app:frames(30)
	app:command("goal_running")
	app:frames(30)
	expect(app:error()).to_be_nil()
	return app
end

test("Codex goal commands send mid-turn without queueing or replacing in-flight tools", function()
	local app = open()
	for _, text in { "/goal", "/goal pause", "/goal resume", "/goal clear", "/goal ship it" } do
		app:type('role:textbox "Message"', text)
		app:frames(2)
		expect(app:has('role:button "Send message"')).to_be(true)
		app:click('role:button "Send message"')
		app:frames(10)
	end
	local calls = app:state("goal_send_calls")
	expect(#calls).to_be(5)
	for _, req in calls do
		expect(type(req.message_id)).to_be("string")
	end
	expect(calls[2].text).to_be("/goal pause")
	local draft = app:state("chat.draft")
	expect(draft.id).to_be("in-flight")
	expect(draft.tools[1].output).to_be("unfinished output")
	local queue = app:state("chat.session").queue
	expect(queue[1].id).to_be("q1")
	expect(queue[2].id).to_be("q2")
	app:type('role:textbox "Message"', "third ordinary")
	app:frames(2)
	expect(app:has('role:button "Queue message"')).to_be(true)
	app:key("Enter")
	app:frames(10)
	calls = app:state("goal_send_calls")
	expect(calls[6].message_id).to_be_nil()
	expect(calls[6].text).to_be("third ordinary")
	expect(app:error()).to_be_nil()
end)

test("goal refusal shows the engine attachment and selected-skill messages and restores the draft", function()
	local app = open()
	for _, case in {
		{ text = "/goal pause", error = "Codex goal commands cannot include attachments; send them in a separate prompt", cargo = { { id = "f1", kind = "file", path = "/tmp/test.txt", name = "test.txt" } } },
		{ text = "/goal use $check", error = "Codex goals cannot include skill selections; send them in a separate prompt", cargo = {} },
	} do
		app:command("goal_skill")
		app:set_state("goal_send_reject", case.error)
		app:set_state("chat.composer.cargo", case.cargo)
		app:type('role:textbox "Message"', case.text)
		app:key("Enter")
		app:frames(20)
		expect(app:has(`~"{case.error}"`)).to_be(true)
		expect(app:text('role:textbox "Message"')).to_be(case.text)
		app:click('role:textbox "Message"')
		app:key("Ctrl+a")
		app:key("Backspace")
	end
	expect(app:error()).to_be_nil()
end)

test("Codex goal detection respects command boundaries and selected invocation links", function()
	local app = open()
	app:command("goal_parser")
	local got = app:state("goal_parser_results")
	for i, want in { true, true, true, false, false, false, false, false, true, false } do
		expect(got[i]).to_be(want)
	end
end)

test("a goal chosen from command completions sends immediately during a question", function()
	local app = open()
	app:type('role:textbox "Message"', "/go")
	app:frames(20)
	app:key("Enter") -- choose the native command as an editor chip
	app:frames(10)
	app:type('role:textbox "Message"', " pause")
	local session = table.clone(app:state("chat.session"))
	session.ask = { request = "q1", kind = "question", question = {
		header = "Question", text = "Which branch?", options = { { value = "main", label = "main" } },
	} }
	app:set_state("chat.session", session)
	app:frames(10)
	expect(app:has('role:button "Send message"')).to_be(true)
	app:key("Enter")
	app:frames(10)
	local calls = app:state("goal_send_calls")
	expect(#calls).to_be(1)
	expect(calls[1].text).to_contain("zeron-invoke:")
	expect(calls[1].text).to_contain(" pause")
	expect(type(calls[1].message_id)).to_be("string")
	expect(app:state("chat.session").ask.request).to_be("q1")
	expect(app:error()).to_be_nil()
end)

test("a goal with Codex picked queues behind a running Claude turn", function()
	local app = open()
	local session = table.clone(app:state("chat.session"))
	session.harness, session.agent, session.model = "claude-code", "claude-code", "claude-code/test"
	app:set_state("chat.session", session)
	app:frames(10)
	app:set_state("chat_model", "codex/test")
	app:frames(10)
	app:type('role:textbox "Message"', "/goal pause")
	app:frames(10)
	expect(app:has('role:button "Queue message"')).to_be(true)
	app:click('role:button "Queue message"')
	app:frames(10)
	local calls = app:state("goal_send_calls")
	expect(#calls).to_be(1)
	expect(calls[1].harness).to_be("codex")
	expect(calls[1].message_id).to_be_nil()
	expect(app:state("chat.session").harness).to_be("claude-code")
	expect(app:state("chat.session").running).to_be(true)
	expect(app:state("calls")).never.to_contain("interrupt:")
	expect(app:state("chat.session").queue[1].id).to_be("q1")
	expect(app:state("chat.draft").id).to_be("in-flight")
	expect(app:state("chat.draft").tools[1].output).to_be("unfinished output")
	expect(app:error()).to_be_nil()
end)

test("a goal queues across providers without answering a pending question", function()
	for _, providers in { { running = "claude-code", selected = "codex" }, { running = "codex", selected = "claude-code" } } do
		local app = open()
		app:set_state("chat.catalog", { state = "ready", harnesses = {
			{ id = "codex", label = "Codex", mark = "codex" }, { id = "claude-code", label = "Claude", mark = "claude" },
		}, models = {
			{ value = "codex/test", label = "Codex test", harness = "codex" },
			{ value = "claude-code/test", label = "Claude test", harness = "claude-code" },
		} })
		local session = table.clone(app:state("chat.session"))
		session.harness, session.agent, session.model = providers.running, providers.running, `{providers.running}/test`
		session.ask = { request = "q1", kind = "question", question = {
			header = "Question", text = "Which branch?", options = { { value = "main", label = "main" } },
		} }
		app:set_state("chat.session", session)
		app:frames(10)
		app:set_state("chat_model", `{providers.selected}/test`)
		app:set_state("chat.composer.chosen", { main = true })
		app:frames(10)
		app:type('role:textbox "Message"', "/goal pause")
		app:frames(10)
		expect(app:has('role:button "Queue message"')).to_be(true)
		app:key("Enter")
		app:frames(10)
		local calls = app:state("goal_send_calls")
		expect(#calls).to_be(1)
		expect(calls[1].text).to_be("/goal pause")
		expect(calls[1].harness).to_be(providers.selected)
		expect(calls[1].message_id).to_be_nil()
		expect(#app:state("goal_question_answers")).to_be(0)
		expect(app:state("chat.session").ask.request).to_be("q1")
		expect(app:state("chat.session").harness).to_be(providers.running)
		expect(app:state("chat.session").running).to_be(true)
		expect(app:state("chat.session").queue[1].id).to_be("q1")
		expect(app:state("chat.composer.chosen").main).to_be(true)
		expect(app:state("calls")).never.to_contain("interrupt:")
		expect(app:state("chat.draft").tools[1].output).to_be("unfinished output")
		-- Ordinary text still answers the same question after the command queues.
		app:type('role:textbox "Message"', "Use main")
		app:key("Enter")
		app:frames(10)
		local answers = app:state("goal_question_answers")
		expect(#answers).to_be(1)
		expect(answers[1].request).to_be("q1")
		expect(answers[1].answer.text).to_be("Use main")
		expect(answers[1].answer.values[1]).to_be("main")
		expect(#app:state("goal_send_calls")).to_be(1)
		expect(app:error()).to_be_nil()
	end
end)

test("a first goal hands staged context to the created chat even when refused", function()
	for _, refused in { false, true } do
		local app = mount("goal_send_fixture.luau")
		app:resize(1000, 850)
		app:command("go_home")
		app:frames(30)
		app:set_state("chat.composer.cargo", { { id = "goal-file", kind = "file", path = "/tmp/keep.txt", name = "keep.txt" } })
		app:set_state("chat.composer.quotes", { quote = "Keep this passage" })
		local why = "Codex goal commands cannot include attachments; send them in a separate prompt"
		if refused then app:set_state("goal_send_reject", why) end
		app:type('role:textbox "Message"', "/goal map the moon")
		app:key("Enter")
		app:frames(30)
		local calls = app:state("goal_send_calls")
		expect(#calls).to_be(1)
		local chat = calls[1].session
		expect(type(chat)).to_be("string")
		expect(calls[1].text).to_be("/goal map the moon")
		expect(app:state("chat.composer.here")).to_be(chat)
		local cargo = app:state("chat.composer.cargo")
		expect(#cargo).to_be(1)
		expect(cargo[1].path).to_be("/tmp/keep.txt")
		expect(app:state("chat.composer.quotes").quote).to_be("Keep this passage")
		if refused then
			expect(app:has(`~"{why}"`)).to_be(true)
			expect(app:text('role:textbox "Message"')).to_be("/goal map the moon")
		end
		-- A later prompt still carries the file, including after leaving/reopening.
		app:command("go_s2")
		app:frames(10)
		app:set_state("goal_send_reject", nil)
		app:command("go_home")
		app:frames(10)
		expect(#app:state("chat.composer.cargo")).to_be(0)
		app:command("goal_open_created")
		app:frames(20)
		expect(app:state("chat.composer.here")).to_be(chat)
		expect(#app:state("chat.composer.cargo")).to_be(1)
		expect(app:state("chat.composer.quotes").quote).to_be("Keep this passage")
		app:set_state("chat.composer.text", "")
		app:frames(2)
		app:type('role:textbox "Message"', "Use the staged file")
		app:key("Enter")
		app:frames(20)
		calls = app:state("goal_send_calls")
		expect(#calls).to_be(2)
		expect(calls[2].attachments[1].path).to_be("/tmp/keep.txt")
		expect(app:error()).to_be_nil()
	end
end)

test("a goal whose new chat cannot be created restores its staged context", function()
	local app = mount("goal_send_fixture.luau")
	app:resize(1000, 850)
	app:command("go_home")
	app:frames(30)
	app:set_state("chat.composer.cargo", { { id = "goal-file", kind = "file", path = "/tmp/keep.txt", name = "keep.txt" } })
	app:set_state("chat.composer.quotes", { quote = "Keep this passage" })
	app:command("create_fails")
	app:type('role:textbox "Message"', "/goal map the moon")
	app:key("Enter")
	app:frames(30)
	expect(#app:state("goal_send_calls")).to_be(0)
	expect(app:state("chat.composer.here")).to_be("")
	expect(#app:state("chat.composer.cargo")).to_be(1)
	expect(app:state("chat.composer.quotes").quote).to_be("Keep this passage")
	expect(app:error()).to_be_nil()
end)
