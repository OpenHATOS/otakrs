import { DiagnosticSeverity, Parser, fromFile } from '@asyncapi/parser';

const file = process.argv[2];
const { document, diagnostics } = await fromFile(new Parser(), file).parse();

for (const { source, range, severity, code, message } of diagnostics) {
  const { line, character } = range.start;
  console.error(`${source ?? file}:${line + 1}:${character + 1} ${DiagnosticSeverity[severity]} ${code}: ${message}`);
}

if (!document || diagnostics.some(({ severity }) => severity === DiagnosticSeverity.Error)) {
  process.exitCode = 1;
} else {
  console.log(`${file} is valid.`);
}
