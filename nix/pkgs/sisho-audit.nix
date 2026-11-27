{
  craneLib,
  git,
}:
let
  src = ../..;

  commonArgs = {
    inherit src;

    pname = "sisho-audit";
    version = "0.1.0";
  };

  cargoArtifacts = craneLib.buildDepsOnly commonArgs;
in
craneLib.buildPackage (
  commonArgs
  // {
    inherit cargoArtifacts;

    cargoExtraArgs = "-p sisho-audit";

    doCheck = true;
    nativeCheckInputs = [ git ];
  }
)
