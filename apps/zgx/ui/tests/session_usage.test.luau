local function mounted(): any
	local app = mount("composer_place_fixture.luau")
	app:resize(900, 360)
	app:frames(30)
	return app
end

local function showing(app: any, selector: string): boolean
	if not app:has(selector) then
		return false
	end
	local first = string.match(app:tree(selector .. "[1]"), "[^\n]+") or ""
	return string.find(first, " hidden", 1, true) == nil
end

local function hover(app: any)
	app:hover("#composer-context")
	app:wait("#never-shown", { timeout_ms = 900 })
	app:frames(30)
end

local function identity(app: any, selector: string): string?
	return string.match(app:tree(selector), "@(%d+)")
end

local function one_frame(app: any)
	local function box(selector: string): { number }
		local first = string.match(app:tree(selector), "[^\n]+") or ""
		local x, y, w, h = string.match(first, " (%-?%d+),(%-?%d+) (%d+)x(%d+)")
		return { tonumber(x) or -1, tonumber(y) or -1, tonumber(w) or -1, tonumber(h) or -1 }
	end
	local layer = box('role:dialog "Tooltip"')
	local card = box("#composer-context-card")
	for i = 1, 4 do
		expect(math.abs(layer[i] - card[i]) <= 0.5).to_be(true)
	end
	expect(app:count('role:dialog "Tooltip" >> .hover-card-frame')).to_be(1)
end

test("context-only usage keeps the context card without session rows", function()
	local app = mounted()
	hover(app)
	expect(app:has("#composer-context-card")).to_be(true)
	expect(app:text("#composer-context-used")).to_be("408,389 / 1,000,000 tokens")
	expect(app:text("#composer-context-left")).to_be("591,611 tokens remaining")
	expect(app:has("#composer-session-card")).to_be(false)
	expect(app:has("#composer-session-input")).to_be(false)
	expect(app:has("#composer-session-output")).to_be(false)
	expect(app:has("#composer-session-cache")).to_be(false)
	one_frame(app)
	expect(app:error()).to_be(nil)
end)

test("session usage alone shows the meter and the three cumulative metrics", function()
	local app = mounted()
	app:set_state("test_place_usage", { session = { input_tokens = 1200, output_tokens = 34, cached_input_tokens = 900 } })
	app:frames(30)
	expect(showing(app, "#composer-context")).to_be(true)
	expect(app:text("#composer-session-total")).to_be("1.2K")
	hover(app)
	expect(app:has("#composer-session-card")).to_be(true)
	expect(app:has('#composer-session-card >> "Input tokens"')).to_be(true)
	expect(app:has('#composer-session-card >> "Output tokens"')).to_be(true)
	expect(app:has('#composer-session-card >> "Cache hit rate"')).to_be(true)
	expect(app:text("#composer-session-input")).to_be("1,200")
	expect(app:text("#composer-session-output")).to_be("34")
	expect(app:text("#composer-session-cache")).to_be("75.0%")
	expect(app:text("#composer-context-used")).to_be("Context usage not reported by this agent yet")
	one_frame(app)
	expect(app:error()).to_be(nil)
end)

test("session usage and context follow updates and clearing independently", function()
	local app = mounted()
	app:set_state("test_place_usage", { tokens = 500, window = 1000, session = { input_tokens = 1000000, output_tokens = 1500000, cached_input_tokens = 250000 } })
	app:frames(30)
	expect(showing(app, "#composer-context")).to_be(true)
	expect(app:text("#composer-session-total")).to_be("2.5M")
	hover(app)
	expect(app:text("#composer-session-input")).to_be("1,000,000")
	expect(app:text("#composer-session-output")).to_be("1,500,000")
	expect(app:text("#composer-session-cache")).to_be("25.0%")
	expect(app:text("#composer-context-used")).to_be("500 / 1,000 tokens")
	expect(app:text("#composer-context-left")).to_be("500 tokens remaining")
	expect(app:has('#composer-context-card >> "50%"')).to_be(true)
	one_frame(app)
	local total_node = identity(app, "#composer-session-total")
	local input_node = identity(app, "#composer-session-input")
	local context_node = identity(app, "#composer-context-used")
	local card_node = identity(app, "#composer-context-card")
	app:set_state("test_place_usage", { tokens = 700, window = 1000, session = { input_tokens = 1000000000, output_tokens = 200000000, cached_input_tokens = 0 } })
	app:frames(30)
	expect(app:text("#composer-session-total")).to_be("1.2B")
	expect(app:text("#composer-session-cache")).to_be("0.0%")
	expect(identity(app, "#composer-session-total")).to_be(total_node)
	expect(identity(app, "#composer-session-input")).to_be(input_node)
	expect(identity(app, "#composer-context-used")).to_be(context_node)
	app:set_state("test_place_usage", { tokens = 700, window = 1000 })
	app:frames(30)
	expect(showing(app, "#composer-context")).to_be(true)
	expect(showing(app, "#composer-session-total")).to_be(false)
	expect(app:has("#composer-session-card")).to_be(false)
	expect(app:has("#composer-session-input")).to_be(false)
	expect(app:has("#composer-session-output")).to_be(false)
	expect(app:has("#composer-session-cache")).to_be(false)
	expect(app:text("#composer-context-used")).to_be("700 / 1,000 tokens")
	expect(app:text("#composer-context-left")).to_be("300 tokens remaining")
	expect(identity(app, "#composer-context-card")).to_be(card_node)
	expect(identity(app, "#composer-context-used")).to_be(context_node)
	one_frame(app)
	app:set_state("test_place_usage", { window = 1000, session = { input_tokens = 10 } })
	app:frames(30)
	expect(app:text("#composer-context-used")).to_be("1,000 token capacity")
	expect(app:text("#composer-context-left")).to_be("Waiting for context usage")
	expect(app:text("#composer-session-input")).to_be("10")
	expect(app:text("#composer-session-output")).to_be("—")
	expect(app:text("#composer-session-cache")).to_be("—")
	expect(identity(app, "#composer-context-card")).to_be(card_node)
	one_frame(app)
	app:set_state("test_place_usage", nil)
	app:frames(30)
	expect(showing(app, "#composer-context")).to_be(false)
	expect(app:error()).to_be(nil)
end)

test("session usage from the host chat record reaches the live composer", function()
	local app = mount("chat_fixture.luau")
	app:resize(900, 700)
	app:frames(30)
	local chat = table.clone(app:state("chat.session"))
	chat.session_usage = { input_tokens = 2000, output_tokens = 500, cached_input_tokens = 1000 }
	app:set_state("chat.session", chat)
	app:frames(30)
	expect(showing(app, "#composer-context")).to_be(true)
	expect(app:text("#composer-session-total")).to_be("2.5K")
	chat = table.clone(app:state("chat.session"))
	chat.session_usage = nil
	app:set_state("chat.session", chat)
	app:frames(30)
	expect(showing(app, "#composer-context")).to_be(false)
	expect(app:error()).to_be(nil)
end)

test("session usage distinguishes missing and zero counters and rejects invalid cache rates", function()
	local app = mounted()
	app:set_state("test_place_usage", { session = {} })
	app:frames(30)
	expect(showing(app, "#composer-context")).to_be(true)
	expect(app:text("#composer-session-total")).to_be("—")
	hover(app)
	expect(app:text("#composer-session-input")).to_be("—")
	expect(app:text("#composer-session-output")).to_be("—")
	expect(app:text("#composer-session-cache")).to_be("—")
	app:set_state("test_place_usage", { session = { input_tokens = 0, output_tokens = 0, cached_input_tokens = 0 } })
	app:frames(30)
	expect(app:text("#composer-session-total")).to_be("0")
	expect(app:text("#composer-session-input")).to_be("0")
	expect(app:text("#composer-session-output")).to_be("0")
	expect(app:text("#composer-session-cache")).to_be("—")
	app:set_state("test_place_usage", { session = { input_tokens = 10, cached_input_tokens = 11 } })
	app:frames(30)
	expect(app:text("#composer-session-total")).to_be("—")
	expect(app:text("#composer-session-input")).to_be("10")
	expect(app:text("#composer-session-output")).to_be("—")
	expect(app:text("#composer-session-cache")).to_be("—")
	app:set_state("test_place_usage", { session = { output_tokens = 10 } })
	app:frames(30)
	expect(app:text("#composer-session-total")).to_be("—")
	expect(app:text("#composer-session-input")).to_be("—")
	expect(app:text("#composer-session-output")).to_be("10")
	expect(app:text("#composer-session-cache")).to_be("—")
	expect(app:error()).to_be(nil)
end)

test("session total uses compact K M and B units at their boundaries", function()
	local app = mounted()
	for _, sample in {
		{ 999, "999" },
		{ 1000, "1K" },
		{ 999499, "999.5K" },
		{ 999500, "1M" },
		{ 1000000, "1M" },
		{ 999500000, "1B" },
		{ 1000000000, "1B" },
	} do
		app:set_state("test_place_usage", { session = { input_tokens = sample[1], output_tokens = 0 } })
		app:frames(30)
		expect(app:text("#composer-session-total")).to_be(sample[2])
	end
	expect(app:error()).to_be(nil)
end)
