package service

import "github.com/rangertaha/scratchy/pkg/middleware"

// Middleware runs around every HTTP request, before the token is checked.
var Middleware = middleware.ForHTTP("api")
