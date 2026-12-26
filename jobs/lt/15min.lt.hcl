job "15min.lt" {
  title      = "15min"
  lang       = "lt"
  schedule   = "45 18 * * *"
  domains    = ["www.15min.lt"]
  start_urls = ["https://www.15min.lt/naujienos", "https://www.15min.lt/verslas"]

  rule {
    id            = "articles"
    allow         = ["^/(?:[a-z0-9-]+/)?naujiena/[a-z0-9-]+(?:/[a-z0-9-]+)?/[a-z0-9-]+-\\d+-\\d{6,}$"]
    deny          = ["/naujiena/pranesimai/", "/naujiena/[a-z0-9-]+/pranesimai/", "/projektas/"]
    content_types = ["html"]
    extractors    = ["article", "comment"]
  }

  rule {
    id = "sections"
    allow = [
      "^/(?:naujienos|verslas|sportas|kultura)(?:/naujienos/[a-z0-9-]+)?$",
      "^/naujienos/aktualu/[a-z0-9-]+$",
    ]
    content_types = ["html"]
  }

  rule {
    id = "profile"
    allow = [
      "^/(author|authors|people|staff|profile|profiles|journalist|journalists|reporter|reporters|columnist|columnists|team|autor|autora|autores|auteur|auteurs|autore|autori|autoren|yazar|yazarlar|penulis|skribent|forfatter)/[^/?#]+/?$",
    ]
    content_types = ["html"]
    follow        = false
    extractor     = "person"
  }

  extractor "article" {
    extends = "article"

    prop "title" {
      selector {
        kind     = "css"
        value    = "h1"
        priority = 3
      }
      selector {
        kind     = "jsonld"
        value    = "$..headline"
        priority = 2
      }
      selector {
        kind     = "attr"
        value    = "meta[property='og:title']@content"
        priority = 1
      }
    }

    prop "description" {
      selector {
        kind     = "css"
        value    = "div.intro"
        priority = 3
      }
      selector {
        kind     = "attr"
        value    = "meta[property='og:description']@content"
        priority = 2
      }
      selector {
        kind     = "attr"
        value    = "meta[name='description']@content"
        priority = 1
      }
    }

    prop "body" {
      type = "list(string)"
      selector {
        kind     = "css"
        value    = "div.text > p"
        priority = 2
      }
      selector {
        kind     = "css"
        value    = "article p"
        priority = 1
      }
    }

    prop "authors" {
      type = "list(string)"
      selector {
        kind     = "css"
        value    = ".author-info a.author-name"
        priority = 4
      }
      selector {
        kind     = "jsonld"
        value    = "$[?(@['@type']=='NewsArticle')].author..name"
        priority = 3
      }
      selector {
        kind     = "jsonld"
        value    = "$..author..name"
        priority = 2
      }
      selector {
        kind     = "attr"
        value    = "meta[name='author']@content"
        priority = 1
      }
    }

    prop "published" {
      type = "date"
      selector {
        kind     = "jsonld"
        value    = "$[?(@['@type']=='NewsArticle')].datePublished"
        priority = 3
        transform "date" {
        }
      }
      selector {
        kind     = "attr"
        value    = "meta[property='article:published_time']@content"
        priority = 2
        transform "date" {
        }
      }
      selector {
        kind     = "jsonld"
        value    = "$..datePublished"
        priority = 1
        transform "date" {
        }
      }
    }

    prop "modified" {
      type = "date"
      selector {
        kind     = "jsonld"
        value    = "$[?(@['@type']=='NewsArticle')].dateModified"
        priority = 3
        transform "date" {
        }
      }
      selector {
        kind     = "attr"
        value    = "meta[property='article:modified_time']@content"
        priority = 2
        transform "date" {
        }
      }
      selector {
        kind     = "jsonld"
        value    = "$..dateModified"
        priority = 1
        transform "date" {
        }
      }
    }
  }

  settings {
    page_limit  = 200
    depth_limit = 2
    delay       = "2s"
    per_host    = 1
  }
}
