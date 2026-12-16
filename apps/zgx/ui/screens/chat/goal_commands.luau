-- Native goal controls bypass local holds and the optimistic turn placeholder.
-- The host applies the authoritative protocol parser before choosing run/queue.
local M = {}

-- Controls carry the current settings, without taking any staged context.
function M.control_request(id: string, command: string): any
	local shared = require("@app/screens/chat/shared")
	local store = require("@app/screens/chat/store")
	local req = table.clone(shared.picks:get()[id] or {})
	req.session, req.text = id, command
	if req.model then
		for _, model in store.catalog:get().models do
			if model.value == req.model then
				req.harness = model.harness
				break
			end
		end
		req.harness = req.harness or string.match(req.model, "^([^/]+)/")
	end
	return req
end

function M.is_goal(harness: string?, text: string): boolean
	if harness ~= "codex" then
		return false
	end
	local prefix, rest = string.match(text, "^([ \t\r\n]*)(.*)$")
	if not prefix or not rest then
		return false
	end
	local indent = string.match(prefix, "([^\r\n]*)$") or ""
	if #indent >= 4 or string.find(indent, "\t", 1, true) then
		return false
	end
	-- A command chosen from completions is an invocation link, including when
	-- the editor rendered it as an atom. Decode only its leading command.
	local hex, tail = string.match(rest, "^%[/goal%]%(zeron%-invoke:([%da-f]+)%)(.*)$")
	if hex and tail and #hex % 2 == 0 then
		local decoded = string.gsub(hex, "..", function(pair: string): string
			return string.char(tonumber(pair, 16) :: number)
		end)
		local ok, invocation = pcall(ui.json.decode, decoded)
		if ok and type(invocation) == "table" and invocation.kind == "command" and invocation.name == "goal" then
			rest = "/goal" .. tail
		end
	end
	return rest == "/goal" or string.match(rest, "^/goal%s") ~= nil
end

function M.error(err: any): string?
	return if type(err) == "table" and type(err.message) == "string" then err.message elseif type(err) == "string" then err else nil
end

-- Recognition keeps commands out of question answers; it grants no queue bypass.
function M.is_command(session: any, selected_harness: string?, text: string): boolean
	return M.is_goal(selected_harness, text) or M.is_goal(if session then session.harness else nil, text)
end

function M.immediate(session: any, harness: string?, text: string): boolean
	return M.is_goal(harness, text)
		and (not session or session.running ~= true or session.harness == "codex")
end

return M
