module github.com/acme/go-app

go 1.22

require (
	github.com/acme/go-core v1.2.0
	github.com/acme/go-indirect v1.2.0 // indirect
)

replace github.com/acme/go-core => ../core
