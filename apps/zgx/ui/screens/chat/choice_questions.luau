-- Non-blocking Codex questions share the wizard, but never the native response
-- protocol or the staged prompt. The answer has its own editor and lifetime.
local store = require("@app/screens/chat/store")
local M = {}

function M.bind(b: any, native: any): any
	local scope = b.choice_key or b.id() or "main"
	local function state(key: string, initial: any): any
		return ui.state(`choice:{scope}:{key}`, initial)
	end
	local current = state("current", nil :: any)
	local retired = state("retired", {} :: { [string]: boolean })
	local page = state("page", 1)
	local answers = state("answers", {} :: { any })
	local text = state("text", "")
	local chosen = state("chosen", {} :: { [string]: boolean })
	local sending = state("sending", false)
	local generation = state("generation", 0)
	local function source(): any
		local s = b.session()
		local c = if s and s.harness == "codex" then s.choice else nil
		if c and c.kind == "text" and s.running then return nil end
		return if c then { id = s.id, choice = c, key = `{s.id}:{c.request}` } else nil
	end
	ui.effect(function()
		local next = source()
		local was = current:peek()
		if (if next then next.key else nil) ~= (if was then was.key else nil) then
			current:set(next)
			page:set(1)
			answers:set({})
			text:set("")
			chosen:set({})
		end
	end)
	local active = ui.computed(function(): any
		local c = current:get()
		return if c and not retired:get()[c.key] and not native.ask:get() then c else nil
	end)
	local question = ui.computed(function(): any
		local c = active:get()
		if not c then return native.question:get() end
		local q = table.clone(c.choice.questions[page:get()])
		q.followup, q.page, q.pages = true, page:get(), #c.choice.questions
		q.identity = c.key
		q.inferred = c.choice.kind == "text"
		return q
	end)
	local function retire()
		generation:add(1)
		local c = current:peek()
		if c then
			local all = table.clone(retired:peek())
			all[c.key] = true
			retired:set(all)
		end
	end
	local function pick(value: string)
		if not active:peek() then native.on_pick(value); return end
		local q = question:peek()
		local now = table.clone(chosen:peek())
		if q.multi then now[value] = not now[value] or nil else now = { [value] = true } end
		chosen:set(now)
	end
	local function answer(a: any)
		local c = active:peek()
		if not c then native.on_answer(a); return end
		if sending:peek() then return end
		local at = page:peek()
		local value = string.match(a.text or "", "^%s*(.-)%s*$") or ""
		local labels = {}
		for _, option in c.choice.questions[at].options do
			if table.find(a.values, option.value) then table.insert(labels, option.label) end
		end
		if value == "" then value = table.concat(labels, "\n") end
		if value == "" then return end
		local all = table.clone(answers:peek())
		all[at] = { value = value, text = a.text, chosen = table.clone(chosen:peek()) }
		answers:set(all)
		if at < #c.choice.questions then
			page:set(at + 1)
			local saved = all[at + 1]
			text:set(if saved then saved.text else "")
			chosen:set(if saved then saved.chosen else {})
			return
		end
		local parts = {}
		for i, q in c.choice.questions do
			table.insert(parts, if #c.choice.questions == 1 then all[i].value else `{q.text}\n{all[i].value}`)
		end
		sending:set(true)
		retire()
		local attempt = generation:peek()
		store.send({ session = c.id, text = table.concat(parts, "\n\n"), question_request = c.choice.request, message_id = store.new_id() } :: any):after(function()
			sending:set(false)
		end, function()
			sending:set(false)
			local now = source()
			if generation:peek() == attempt and now and now.key == c.key and current:peek() and current:peek().key == c.key then
				local r = table.clone(retired:peek())
				r[c.key] = nil
				retired:set(r)
			end
			if b.say then b.say("danger", "chat.composer.didnt_send") end
		end)
	end
	local out = table.clone(native)
	out.question = question
	out.answer_text = text
	out.chosen = ui.computed(function(): any
		return if active:get() then chosen:get() else b.chosen:get()
	end)
	out.on_pick, out.on_answer = pick, answer
	out.on_close_question = function()
		if active:peek() then retire() else native.on_close_question() end
	end
	out.on_back = function()
		if not active:peek() then native.on_back(); return end
		local at = page:peek()
		if at <= 1 then return end
		local all = table.clone(answers:peek())
		all[at] = { text = text:peek(), chosen = table.clone(chosen:peek()) }
		answers:set(all)
		page:set(at - 1)
		local saved = all[at - 1]
		text:set(if saved then saved.text else "")
		chosen:set(if saved then saved.chosen else {})
	end
	-- Capture the question at send time. A failed message leaves it open,
	-- and a late acknowledgement cannot dismiss a newer question.
	out.message_delivery = function(id: string?): () -> ()
		local sent = current:peek()
		return function()
			local now = current:peek()
			if sent and sent.id == id and now and now.key == sent.key then
				retire()
			end
		end
	end
	return out
end
return M
