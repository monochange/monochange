import { APP_TITLE, DEFAULT_ES_GREETING } from "../src/index.ts";

if (!APP_TITLE || !DEFAULT_ES_GREETING) {
	throw new Error("missing web title or greeting");
}
