local ANSWER = 'role:textbox "Type your own answer, or pick an option above"'
local SEND = 'role:button "Send answer"'

local function open(options: { any }, more: boolean?): any
	local app = mount("choice_question_keys_fixture.luau")
	app:resize(1000, 850)
	app:command("go_s2")
	app:frames(30)
	app:command("goal_running")
	app:frames(30)
	local s = table.clone(app:state("chat.session"))
	local questions = { { text = "Which branch?", options = options } }
	if more then table.insert(questions, { text = "Which server?", options = { { value = "local", label = "Local" } } }) end
	s.choice = { kind = "async", request = "async:keys", questions = questions }
	app:set_state("chat.session", s)
	app:frames(15)
	expect(app:error()).to_be_nil()
	return app
end

local OPTIONS = {
	{ value = "main", label = "Main" },
	{ value = "release", label = "Release" },
	{ value = "dev", label = "Dev" },
}

test("Codex choices keys: digits without matching options remain custom text", function()
	for _, case in {
		{ options = {}, keys = { "2", "0", "2", "6" }, text = "2026" },
		{ options = OPTIONS, keys = { "0" }, text = "0" },
		{ options = OPTIONS, keys = { "7" }, text = "7" },
	} do
		local app = open(case.options)
		app:click(ANSWER)
		for _, key in case.keys do app:key(key) end
		app:frames(5)
		local unhandled = app:state("choice_unhandled_keys")
		expect(table.concat(unhandled)).to_be(case.text)
		-- The harness sends text separately from key presses, as a platform does.
		app:type(ANSWER, case.text)
		expect(app:text(ANSWER)).to_be(case.text)
		app:click(SEND)
		app:frames(15)
		expect(app:state("goal_send_calls")[1].text).to_be(case.text)
		expect(app:error()).to_be_nil()
	end
end)

test("Codex choices keys: valid digit selects its option", function()
	local app = open(OPTIONS)
	app:click(ANSWER)
	app:key("2")
	app:frames(5)
	expect(app:text(ANSWER)).to_be("")
	app:click(SEND)
	app:frames(15)
	expect(app:state("goal_send_calls")[1].text).to_be("Release")
	expect(app:error()).to_be_nil()
end)

test("Codex choices keys: Escape preserves a custom answer and a selected option on the first page", function()
	local app = open(OPTIONS)
	app:type(ANSWER, "My branch")
	app:key("Escape")
	app:frames(10)
	expect(app:has(ANSWER)).to_be(true)
	expect(app:text(ANSWER)).to_be("My branch")
	app:click(SEND)
	app:frames(15)
	expect(app:state("goal_send_calls")[1].text).to_be("My branch")

	local selected = open(OPTIONS)
	selected:click(ANSWER)
	selected:key("1")
	selected:key("Escape")
	selected:frames(10)
	expect(selected:has(ANSWER)).to_be(true)
	selected:click(SEND)
	selected:frames(15)
	expect(selected:state("goal_send_calls")[1].text).to_be("Main")
	expect(selected:error()).to_be_nil()
end)

test("Codex choices keys: Escape goes back from later pages and closes an empty first page", function()
	local app = open(OPTIONS, true)
	app:click(ANSWER)
	app:key("1")
	app:click('role:button "Next"')
	app:frames(10)
	expect(app:has('role:radiogroup "Which server?"')).to_be(true)
	app:click(ANSWER)
	app:key("Escape")
	app:frames(10)
	expect(app:has('role:radiogroup "Which branch?"')).to_be(true)
	app:click('role:button "Next"') -- The first page still has its selected answer; advance again.
	app:frames(10)
	expect(app:has('role:radiogroup "Which server?"')).to_be(true)
	expect(app:error()).to_be_nil()

	local empty = open(OPTIONS)
	empty:click(ANSWER)
	empty:key("Escape")
	empty:frames(10)
	expect(empty:has(ANSWER)).to_be(false)
	expect(#empty:state("goal_send_calls")).to_be(0)
	expect(empty:error()).to_be_nil()
end)
