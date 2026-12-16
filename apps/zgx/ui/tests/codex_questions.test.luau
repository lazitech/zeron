local ANSWER = 'role:textbox "Type your own answer, or pick an option above"'
local MESSAGE = 'role:textbox "Message"'
local SEND = 'role:button "Send answer"'

local function open(): any
	local app = mount("choice_questions_fixture.luau")
	app:resize(1000, 850)
	app:command("go_s2")
	app:frames(30)
	app:command("goal_running")
	app:frames(30)
	expect(app:error()).to_be_nil()
	return app
end

local function question(kind: string, request: string): any
	return { kind = kind, request = request, questions = { {
		header = "Question", text = "Which branch?", options = {
			{ value = "main", label = "Main" }, { value = "release", label = "Release" },
		},
	} } }
end

local function set_choice(app: any, choice: any, running: boolean?, harness: string?)
	local s = table.clone(app:state("chat.session"))
	s.choice = choice
	if running ~= nil then s.running = running end
	if harness then s.harness = harness end
	app:set_state("chat.session", s)
	app:frames(15)
end

test("Codex choices: async question remains open during a running turn and sends an ordinary message without consuming the draft", function()
	local app = open()
	app:type(MESSAGE, "Keep this draft")
	app:set_state("chat.composer.cargo", { { id = "f1", kind = "file", path = "/tmp/keep.txt", name = "keep.txt" } })
	app:set_state("chat.composer.quotes", { quote = "Keep this passage" })
	set_choice(app, question("async", "async:q"), true, "codex")
	expect(app:has('role:radiogroup "Which branch?"')).to_be(true)
	app:set_state("chat.draft", { id = "in-flight", text = "Working", tools = { { id = "tool2", kind = "run", verb = "Run", target = "check", output = "still running" } } })
	app:frames(10)
	expect(app:has('role:radiogroup "Which branch?"')).to_be(true)
	local s = table.clone(app:state("chat.session"))
	s.running = false -- A closing message and goal continuation leave the question current.
	app:set_state("chat.session", s)
	app:frames(10)
	s = table.clone(app:state("chat.session"))
	s.running = true
	app:set_state("chat.session", s)
	app:frames(10)
	expect(app:has('role:radiogroup "Which branch?"')).to_be(true)
	app:click('role:radio "Main"')
	app:frames(5)
	app:click(SEND)
	app:frames(20)
	local calls = app:state("goal_send_calls")
	expect(#calls).to_be(1)
	expect(calls[1].text).to_be("Main")
	expect(type(calls[1].message_id)).to_be("string")
	expect(#app:state("goal_question_answers")).to_be(0)
	expect(app:text(MESSAGE)).to_be("Keep this draft")
	expect(app:state("chat.composer.cargo")[1].path).to_be("/tmp/keep.txt")
	expect(app:state("chat.composer.quotes").quote).to_be("Keep this passage")
	expect(app:state("chat.draft").tools[1].output).to_be("still running")
	expect(app:has('role:radiogroup "Which branch?"')).to_be(false)
	expect(app:error()).to_be_nil()
end)

test("Codex choices: text choices appear only for settled Codex turns and closing sends nothing", function()
	local app = open()
	local choice = question("text", "text:q")
	set_choice(app, choice, true, "codex")
	expect(app:has('role:radiogroup "Which branch?"')).to_be(false)
	set_choice(app, choice, false, "claude-code")
	expect(app:has('role:radiogroup "Which branch?"')).to_be(false)
	set_choice(app, choice, false, "codex")
	expect(app:has('role:radiogroup "Which branch?"')).to_be(true)
	app:click('role:button "Close without answering"')
	app:frames(10)
	expect(app:has('role:radiogroup "Which branch?"')).to_be(false)
	expect(#app:state("goal_send_calls")).to_be(0)
	expect(#app:state("goal_question_answers")).to_be(0)
	expect(app:error()).to_be_nil()
end)

test("Codex choices: native questions still use the native answer protocol", function()
	local app = open()
	local s = table.clone(app:state("chat.session"))
	s.choice = question("async", "async:parked")
	s.choice.questions[1].text = "Follow-up behind native"
	s.ask = { request = "native:q", kind = "question", question = question("async", "unused").questions[1] }
	app:set_state("chat.session", s)
	app:frames(10)
	app:click('role:radio "Main"')
	app:type(MESSAGE, "Use main")
	app:key("Enter")
	app:frames(15)
	local answers = app:state("goal_question_answers")
	expect(#answers).to_be(1)
	expect(answers[1].request).to_be("native:q")
	expect(app:has(ANSWER)).to_be(false)
	expect(answers[1].answer.text).to_be("Use main")
	expect(answers[1].answer.values[1]).to_be("main")
	expect(#app:state("goal_send_calls")).to_be(0)
	expect(app:error()).to_be_nil()
end)

test("Codex choices: multiple questions send their prompts and picks in one follow-up", function()
	local app = open()
	local choice = question("async", "async:multiple")
	table.insert(choice.questions, { header = "Question", text = "Which server?", options = {
		{ value = "local", label = "Local" }, { value = "remote", label = "Remote" },
	} })
	set_choice(app, choice, true, "codex")
	app:click('role:radio "Main"')
	app:frames(5)
	app:click('role:button "Next"')
	app:frames(10)
	app:type(ANSWER, "Custom server")
	app:click(SEND)
	app:frames(20)
	local calls = app:state("goal_send_calls")
	expect(#calls).to_be(1)
	expect(calls[1].text).to_be("Which branch?\nMain\n\nWhich server?\nCustom server")
	expect(#app:state("goal_question_answers")).to_be(0)
	expect(app:error()).to_be_nil()
end)

test("Codex choices: a failed answer is restored while its question remains current", function()
	local app = open()
	set_choice(app, question("text", "text:retry"), false, "codex")
	app:set_state("goal_send_reject", "offline")
	app:type(ANSWER, "My branch")
	app:click(SEND)
	app:frames(20)
	expect(app:has('role:radiogroup "Which branch?"')).to_be(true)
	expect(app:text(ANSWER)).to_be("My branch")
	app:set_state("goal_send_reject", nil)
	app:click(SEND)
	app:frames(20)
	expect(app:state("goal_send_calls")[2].text).to_be("My branch")
	expect(app:error()).to_be_nil()
end)


test("Codex choices: number keys choose a follow-up and a newer question retires the old one", function()
	local app = open()
	set_choice(app, question("text", "text:old"), false, "codex")
	app:click(ANSWER)
	app:key("2")
	app:frames(5)
	app:click(SEND)
	app:frames(15)
	expect(app:state("goal_send_calls")[1].text).to_be("Release")
	local next = question("text", "text:new")
	next.questions[1].options[1].label = "New main"
	set_choice(app, next, false, "codex")
	expect(app:has('role:radio "New main"')).to_be(true)
	expect(app:has('role:radio "Main"')).to_be(false)
	local s = table.clone(app:state("chat.session"))
	s.choice = nil -- A newer completed message is no longer a choice.
	app:set_state("chat.session", s)
	app:frames(15)
	expect(app:has(SEND)).to_be(false)
	expect(#app:state("goal_send_calls")).to_be(1)
	expect(app:error()).to_be_nil()
end)

test("Codex choices: an ordinary message retires the async panel", function()
	local app = open()
	set_choice(app, question("async", "async:ordinary"), true, "codex")
	app:type(MESSAGE, "Continue with the default")
	app:key("Enter")
	app:frames(20)
	expect(app:state("goal_send_calls")[1].text).to_be("Continue with the default")
	expect(app:has(SEND)).to_be(false)
	expect(#app:state("goal_question_answers")).to_be(0)
	expect(app:error()).to_be_nil()
end)
