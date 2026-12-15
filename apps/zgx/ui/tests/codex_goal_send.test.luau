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
