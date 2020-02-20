from django.contrib import admin

from .models import Service


@admin.register(Service)
class ServiceAdmin(admin.ModelAdmin):
    list_display = ('name', 'type', 'fields', 'description', 'valid')
    list_filter = ('type',)
    actions = ['test']

    def test(self, request, queryset):
        # queryset.save()
        pass
    test.short_description = 'Execute task for testing'
