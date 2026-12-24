package.path = "./?.lua;" .. package.path
local wc = require("wordcount")
local fails = 0
local function eq(got, want, msg)
  if got ~= want then
    fails = fails + 1
    print("FAIL " .. msg .. ": got " .. tostring(got) .. " want " .. tostring(want))
  end
end
eq(wc.count(""), 0, "empty")
eq(wc.count("a b  c"), 3, "three")
eq(pcall(wc.count, 5), false, "non-string raises")
if fails > 0 then os.exit(1) end
print("wordcount tests ok")
