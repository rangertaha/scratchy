from django.contrib import admin

from .models import Service


@admin.register(Service)
class ServiceAdmin(admin.ModelAdmin):
    list_display = ('name', 'description', 'valid')
    actions = ['test']

    def test(self, request, queryset):
        # queryset.save()
        pass
    test.short_description = 'Execute task for testing'

