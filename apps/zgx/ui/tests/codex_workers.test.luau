local function open(): any
	local app = mount("lanes_fixture.luau")
	app:resize(1200, 900)
	app:frames(30)
	return app
end

local function top(app: any, what: string): number?
	for line in app:tree("#codex-workers"):gmatch("[^\n]+") do
		if line:find(what, 1, true) then return tonumber(line:match(" %-?%d+,(%-?%d+) ")) end
	end
	return nil
end

local function worker_node(app: any): string?
	for line in app:tree("#codex-workers"):gmatch("[^\n]+") do
		if line:find('button "Open Codex worker live"', 1, true) then return line:match("@(%d+)") end
	end
	return nil
end

test("Codex workers tally, order, passed fold and tooltip", function()
	local app = open()
	app:command("workers")
	app:frames(30)
	expect(app:tree("#codex-workers")).to_contain("2 running · 1 passed · 1 to check")
	local live = top(app, 'button "Open Codex worker live"')
	local attention = top(app, 'button "Open Codex worker needs-work"')
	expect(live ~= nil and attention ~= nil and live < attention).to_be(true)
	expect(app:has('role:button "Open Codex worker finished"')).to_be(false)
	app:click('role:button "Expand 1 passed Codex workers"')
	app:frames(20)
	expect(app:has('role:button "Open Codex worker finished"')).to_be(true)
	local tip = tostring(app:state("worker_tooltip"))
	expect(tip).to_contain("Working · Sol (medium) · attempt 2")
	expect(tip).to_contain("Running tests")
	expect(tip).to_contain("Tests passed · Review passed")
	expect(tip).to_contain("codex-flow/card/live")
end)

test("worker progress updates keep the keyed row in place", function()
	local app = open()
	app:command("workers")
	app:frames(30)
	local before = worker_node(app)
	expect(before).never.to_be_nil()
	app:command("worker_update")
	app:frames(30)
	expect(worker_node(app)).to_be(before)
	expect(tostring(app:state("worker_tooltip"))).to_contain("Reviewing progress")
end)

test("worker phase changes update the tally and passed fold", function()
	local app = open()
	app:command("workers")
	app:frames(30)
	app:command("worker_passes")
	app:frames(30)
	expect(app:tree("#codex-workers")).to_contain("1 running · 2 passed · 1 to check")
	expect(app:has('role:button "Open Codex worker live"')).to_be(false)
	app:click('role:button "Expand 2 passed Codex workers"')
	app:frames(20)
	expect(app:has('role:button "Open Codex worker live"')).to_be(true)
end)

test("worker no-change results fold with passed cards", function()
	local app = open()
	app:command("workers")
	app:command("worker_no_changes")
	app:frames(30)
	expect(app:tree("#codex-workers")).to_contain("2 running · 1 passed · 1 to check")
	expect(app:has('role:button "Open Codex worker finished"')).to_be(false)
	app:click('role:button "Expand 1 passed Codex workers"')
	app:frames(20)
	expect(app:has('role:button "Open Codex worker finished"')).to_be(true)
	expect(app:tree("#codex-workers")).to_contain("No changes")
end)

test("passed worker pages grow by ten and reset for another chat", function()
	local app = open()
	app:command("workers_many_passed")
	app:frames(30)
	app:click('role:button "Expand 20 passed Codex workers"')
	app:frames(20)
	expect(app:has('role:button "Open Codex worker worker-08"')).to_be(true)
	expect(app:has('role:button "Open Codex worker worker-09"')).to_be(false)
	app:click('#codex-workers >> role:button "Show 10 more"')
	app:frames(20)
	expect(app:has('role:button "Open Codex worker worker-18"')).to_be(true)
	expect(app:has('role:button "Open Codex worker worker-19"')).to_be(false)
	app:click('#codex-workers >> role:button "Show 2 more"')
	app:frames(20)
	expect(app:has('role:button "Open Codex worker worker-20"')).to_be(true)
	app:command("workers_other_chat")
	app:frames(20)
	app:click('role:button "Expand 20 passed Codex workers"')
	app:frames(20)
	expect(app:has('role:button "Open Codex worker worker-08"')).to_be(true)
	expect(app:has('role:button "Open Codex worker worker-09"')).to_be(false)
end)

test("worker tooltips show summary, error and review findings", function()
	local app = open()
	local summary = tostring(app:state("worker_tooltip_summary"))
	expect(summary).to_contain("No changes · Astra · attempt 1")
	expect(summary).to_contain("Nothing changed")
	expect(summary).to_contain("feature/test")
	local failure = tostring(app:state("worker_tooltip_error"))
	expect(failure).to_contain("Command failed")
	expect(failure:find("Review:", 1, true)).to_be_nil()
	local findings = tostring(app:state("worker_tooltip_findings"))
	expect(findings).to_contain("Review: 2 findings")
end)

test("worker words follow Chinese locale", function()
	local app = open()
	app:command("workers")
	app:command("workers_chinese")
	app:frames(30)
	local card = app:tree("#codex-workers")
	expect(card).to_contain("Codex 工作人员")
	expect(card).to_contain("2 个运行中 · 1 个已通过 · 1 个待检查")
	expect(tostring(app:state("worker_tooltip_summary"))).to_contain("无更改 · Astra · 第 1 次尝试")
end)

test("worker result statuses translate in Chinese and keep unknown values", function()
	local app = open()
	app:command("workers_chinese")
	local function tooltip(tests: string, review: string): string
		app:set_state("chat.codex_flow.rows", {
			{ key = "running", title = "results", phase = "working", card = { role = "sol", attempts = 1, testStatus = tests, reviewStatus = review } },
		})
		app:frames(10)
		return tostring(app:state("worker_tooltip"))
	end
	for _, result in {
		{ "passed", "已通过" }, { "failed", "失败" }, { "needs_changes", "需要更改" },
		{ "tests_failed", "失败" }, { "tests_unverified", "未验证" },
		{ "running", "运行中" }, { "skipped", "已跳过" },
	} do
		expect(tooltip(result[1], result[1])).to_contain(`测试 {result[2]} · 审查 {result[2]}`)
	end
	expect(tooltip("future_test_status", "future_review_status")).to_contain("测试 future_test_status · 审查 future_review_status")
end)

test("a recorded worker opens a read-only lane tab", function()
	local app = open()
	app:command("workers")
	app:frames(30)
	app:click('role:button "Open Codex worker live"')
	app:frames(30)
	expect(tostring(app:state("calls"))).to_contain("watch:codex-flow:d:0123456789abcdefabcd:live")
	expect(app:has(".subagent-tab")).to_be(true)
	expect(app:has('.subagent-tab >> role:textbox')).to_be(false)
end)

test("worker transcript reports an unavailable host", function()
	local app = open()
	app:command("workers")
	app:command("worker_transcript_unavailable")
	app:frames(30)
	app:click('role:button "Open Codex worker live"')
	app:frames(30)
	expect(app:tree(".subagent-tab")).to_contain("Status unavailable on this device")
end)

test("an older host reports unavailable", function()
	local app = open()
	app:command("workers_unavailable")
	app:frames(30)
	expect(app:tree("#codex-workers")).to_contain("Status unavailable on this device")
end)
